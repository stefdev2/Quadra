use super::launch_request::StudioTarget;
use super::runners::Runner;
use crate::state::{
    AppState, Client, CommandKey, PresentationMode, Renderer, Session, SwapInterval, TitleBar,
    USE_MONITOR_REFRESH_RATE,
};
use crate::utils::{find_in_path, is_executable_file};
use anyhow::Context;
use gtk::glib;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(not(target_os = "windows"))]
use super::{
    cpu_limit, fast_flags, gpus, live_log, mods, paths, prefix, release_channel, roblox, telemetry,
    web_window,
};
#[cfg(target_os = "windows")]
use super::{fast_flags, paths, roblox, telemetry};
#[cfg(not(target_os = "windows"))]
use nix::sys::prctl::set_pdeathsig;
#[cfg(not(target_os = "windows"))]
use nix::sys::signal::{Signal, killpg, raise};
#[cfg(not(target_os = "windows"))]
use nix::unistd::{Pid, getppid};
#[cfg(not(target_os = "windows"))]
use std::os::unix::process::CommandExt;

const PROTOCOL_STRING_ARGUMENT: &str = "-protocolString";
const FORCE_STOP_DELAY: Duration = Duration::from_secs(10);

#[cfg(not(target_os = "windows"))]
const VULKAN_DRIVERS_VARIABLE: &str = "VK_DRIVER_FILES";
#[cfg(not(target_os = "windows"))]
const GIO_MODULES_VARIABLE: &str = "GIO_EXTRA_MODULES";

struct RunningRoblox {
    #[cfg(not(target_os = "windows"))]
    process_group: i32,
    #[cfg(not(target_os = "windows"))]
    rosemary: PathBuf,
    #[cfg(not(target_os = "windows"))]
    prefix_directory: Option<PathBuf>,
    #[cfg(target_os = "windows")]
    process: std::process::Child,
}

thread_local! {
    static RUNNING_ROBLOX: RefCell<HashMap<Client, RunningRoblox>> = RefCell::default();
}

#[cfg(not(target_os = "windows"))]
pub fn start_roblox(
    state: &AppState,
    runner: &Runner,
    launch_uri: Option<&str>,
) -> anyhow::Result<()> {
    fast_flags::write_client_settings(&state.fast_flags())?;
    if let Some(prefix_directory) = prefix::directory_for(&state.prefix()) {
        release_channel::keep_player_on_production(&prefix_directory);
    }

    let mut command = rosemary_command(state, Client::Player, &runner.executable)?;
    command.arg(roblox::app_path(Client::Player));
    if let Some(launch_uri) = launch_uri {
        command.args([PROTOCOL_STRING_ARGUMENT, launch_uri]);
    }
    command.envs(rosemary_environment(state, Client::Player));
    let web_window = state
        .web_window()
        .then(|| {
            web_window::WebWindow::for_prefix(prefix::directory_for(&state.prefix()).as_deref())
        })
        .flatten();

    run(state, Client::Player, runner, command, web_window)
}

#[cfg(target_os = "windows")]
pub fn start_roblox(
    state: &AppState,
    _runner: &Runner,
    launch_uri: Option<&str>,
) -> anyhow::Result<()> {
    fast_flags::write_client_settings(&state.fast_flags())?;
    let mut command = Command::new(roblox::app_path(Client::Player));
    if let Some(launch_uri) = launch_uri {
        command.args([PROTOCOL_STRING_ARGUMENT, launch_uri]);
    }
    command.envs(roblox_environment(state, Client::Player));
    run(state, Client::Player, command)
}

#[cfg(not(target_os = "windows"))]
pub fn start_studio(
    state: &AppState,
    runner: &Runner,
    target: &StudioTarget,
) -> anyhow::Result<()> {
    fast_flags::write_studio_client_settings(&state.studio_fast_flags())?;
    let mut command = rosemary_command(state, Client::Studio, &runner.executable)?;
    command
        .arg(roblox::app_path(Client::Studio))
        .args(studio_arguments(state, target))
        .envs(rosemary_environment(state, Client::Studio));

    run(state, Client::Studio, runner, command, None)
}

#[cfg(target_os = "windows")]
pub fn start_studio(
    state: &AppState,
    _runner: &Runner,
    target: &StudioTarget,
) -> anyhow::Result<()> {
    fast_flags::write_studio_client_settings(&state.studio_fast_flags())?;
    let mut command = Command::new(roblox::app_path(Client::Studio));
    command
        .args(studio_arguments(state, target))
        .envs(roblox_environment(state, Client::Studio));
    run(state, Client::Studio, command)
}

#[cfg(not(target_os = "windows"))]
fn run(
    state: &AppState,
    client: Client,
    runner: &Runner,
    mut command: Command,
    web_window: Option<web_window::WebWindow>,
) -> anyhow::Result<()> {
    fs::create_dir_all(paths::logs_directory())?;
    let log_path = paths::log_file(client);
    let mut log = File::create(&log_path)?;
    let log_reader = File::open(&log_path)?;
    let web_window =
        web_window.and_then(|web_window| start_web_window(web_window, &mut command, &mut log));

    command
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0);
    cpu_limit::limit(&mut command, state.cpu_core_limit());
    end_when_quadra_ends(&mut command);
    let started_at = Instant::now();

    let mut child = command
        .spawn()
        .with_context(|| format!("Couldn't start {}", command.get_program().display()))?;
    RUNNING_ROBLOX.with_borrow_mut(|running_roblox| {
        running_roblox.insert(
            client,
            RunningRoblox {
                process_group: child.id() as i32,
                rosemary: runner.executable.clone(),
                prefix_directory: prefix::directory_for(&state.prefix()),
            },
        )
    });
    state.set_session(client, Session::Opening);

    let roblox_exited = Arc::new(AtomicBool::new(false));
    live_log::follow(state, client, log_reader, roblox_exited.clone());

    let (exit_sender, exit_receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let exited_cleanly = child.wait().is_ok_and(|status| status.success());
        drop(web_window);
        roblox_exited.store(true, Ordering::Release);
        let _ = exit_sender.send_blocking(exited_cleanly);
    });

    let state = state.clone();
    glib::spawn_future_local(async move {
        let exited_cleanly = exit_receiver.recv().await.unwrap_or(true);
        RUNNING_ROBLOX.with_borrow_mut(|running_roblox| running_roblox.remove(&client));
        let crashed = !exited_cleanly && state.session(client) != Session::Stopping;
        if client == Client::Player {
            state.set_playtime_seconds(state.playtime_seconds() + started_at.elapsed().as_secs());
            report_mods_set_aside(&state, crashed);
        }
        state.set_session(client, Session::Closed);
        super::refresh(&state);
    });

    Ok(())
}

#[cfg(target_os = "windows")]
fn run(state: &AppState, client: Client, mut command: Command) -> anyhow::Result<()> {
    fs::create_dir_all(paths::logs_directory())?;
    let log_path = paths::log_file(client);
    let mut log = File::create(&log_path)?;
    let log_reader = File::open(&log_path)?;

    command
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);

    let started_at = Instant::now();
    let mut child = command
        .spawn()
        .with_context(|| format!("Couldn't start {}", command.get_program().display()))?;
    let process_for_wait = child
        .try_clone()
        .ok_or_else(|| anyhow::anyhow!("Couldn't clone the Roblox process"))?;
    RUNNING_ROBLOX.with_borrow_mut(|running_roblox| {
        running_roblox.insert(client, RunningRoblox { process: child });
    });
    state.set_session(client, Session::Opening);
    state.set_session(client, Session::Open);

    let roblox_exited = Arc::new(AtomicBool::new(false));
    super::live_log::follow(state, client, log_reader, roblox_exited.clone());

    let (exit_sender, exit_receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let exited_cleanly = process_for_wait.wait().is_ok_and(|status| status.success());
        roblox_exited.store(true, Ordering::Release);
        let _ = exit_sender.send_blocking(exited_cleanly);
    });

    let state = state.clone();
    glib::spawn_future_local(async move {
        let exited_cleanly = exit_receiver.recv().await.unwrap_or(true);
        RUNNING_ROBLOX.with_borrow_mut(|running_roblox| running_roblox.remove(&client));
        if client == Client::Player {
            state.set_playtime_seconds(state.playtime_seconds() + started_at.elapsed().as_secs());
        }
        state.set_session(client, Session::Closed);
        super::refresh(&state);
    });

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn hand_to_running_roblox(client: Client, link: &str) -> anyhow::Result<()> {
    RUNNING_ROBLOX.with_borrow(|running_roblox| {
        let running_roblox = running_roblox
            .get(&client)
            .with_context(|| format!("{} isn't running.", client.name()))?;
        let mut handover = second_launch(
            &running_roblox.rosemary,
            &roblox::app_path(client),
            running_roblox.prefix_directory.as_deref(),
            link,
        );
        let mut handover = handover
            .spawn()
            .context("Couldn't pass the sign-in to Roblox")?;
        std::thread::spawn(move || handover.wait());
        Ok(())
    })
}

#[cfg(target_os = "windows")]
pub fn hand_to_running_roblox(client: Client, link: &str) -> anyhow::Result<()> {
    RUNNING_ROBLOX.with_borrow(|running_roblox| {
        let _ = running_roblox;
        let mut handover = Command::new(roblox::app_path(client));
        handover
            .arg(link)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut handover = handover
            .spawn()
            .context("Couldn't pass the sign-in to Roblox")?;
        std::thread::spawn(move || handover.wait());
        Ok(())
    })
}

#[cfg(not(target_os = "windows"))]
pub fn stop_roblox(state: &AppState, client: Client) {
    RUNNING_ROBLOX.with_borrow(|running_roblox| {
        let Some(stopped_roblox) = running_roblox.get(&client) else {
            return;
        };

        let process_group = stopped_roblox.process_group;
        signal_process_group(process_group, Signal::SIGTERM);
        glib::timeout_add_local_once(FORCE_STOP_DELAY, move || {
            if is_still_running(client, process_group) {
                signal_process_group(process_group, Signal::SIGKILL);
            }
        });

        let another_client_keeps_using_the_prefix =
            running_roblox.iter().any(|(&other_client, other_roblox)| {
                other_client != client
                    && state.session(other_client) != Session::Stopping
                    && other_roblox.prefix_directory == stopped_roblox.prefix_directory
            });
        if !another_client_keeps_using_the_prefix {
            stop_prefix_server(stopped_roblox);
        }
    });
}

#[cfg(target_os = "windows")]
pub fn stop_roblox(state: &AppState, client: Client) {
    RUNNING_ROBLOX.with_borrow_mut(|running_roblox| {
        let Some(mut stopped_roblox) = running_roblox.get_mut(&client) else {
            return;
        };

        let process_id = stopped_roblox.process.id();
        let _ = stopped_roblox.process.kill();
        glib::timeout_add_local_once(FORCE_STOP_DELAY, move || {
            if is_still_running(client) {
                let _ = std::process::Command::new("taskkill")
                    .args(["/F", "/T", "/PID", &process_id.to_string()])
                    .status();
            }
        });

        state.set_session(client, Session::Stopping);
    });
}

#[cfg(not(target_os = "windows"))]
fn stop_prefix_server(running_roblox: &RunningRoblox) {
    let mut stop_prefix_server = Command::new(&running_roblox.rosemary);
    stop_prefix_server
        .args(["server", "--stop"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(prefix_directory) = &running_roblox.prefix_directory {
        stop_prefix_server.env("ROSEMARY_PREFIX", prefix_directory);
    }
    if let Ok(mut stopping) = stop_prefix_server.spawn() {
        std::thread::spawn(move || stopping.wait());
    }
}

#[cfg(not(target_os = "windows"))]
fn is_still_running(client: Client, process_group: i32) -> bool {
    RUNNING_ROBLOX.with_borrow(|running_roblox| {
        running_roblox
            .get(&client)
            .is_some_and(|running_roblox| running_roblox.process_group == process_group)
    })
}

#[cfg(target_os = "windows")]
fn is_still_running(client: Client) -> bool {
    RUNNING_ROBLOX.with_borrow(|running_roblox| running_roblox.contains_key(&client))
}

#[cfg(not(target_os = "windows"))]
fn signal_process_group(process_group: i32, signal: Signal) {
    let _ = killpg(Pid::from_raw(process_group), signal);
}

pub fn launch_wrapper_problem(wrapper: &str) -> Option<String> {
    #[cfg(not(target_os = "windows"))]
    {
        match launch_wrapper_words(wrapper) {
            Err(error) => Some(error.to_string()),
            Ok(words) => {
                let program = words.first()?;
                let found = if program.contains('/') {
                    is_executable_file(Path::new(program))
                } else {
                    find_in_path(program).is_some()
                };
                (!found).then(|| format!("{program} isn't installed, or isn't in PATH."))
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = wrapper;
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn start_web_window(
    web_window: web_window::WebWindow,
    roblox: &mut Command,
    log: &mut File,
) -> Option<web_window::RunningWebWindow> {
    let mut command = web_window.command();
    let started = log.try_clone().and_then(|output| {
        command
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output);
        end_when_quadra_ends(&mut command);
        command.spawn()
    });
    match started {
        Ok(process) => {
            let (name, value) = web_window.rosemary_environment();
            roblox.env(name, value);
            Some(web_window.running(process))
        }
        Err(error) => {
            let _ = writeln!(
                log,
                "Quadra couldn't start the web page window, so pages stay in Roblox: {error}"
            );
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn report_mods_set_aside(state: &AppState, crashed: bool) {
    let set_aside = mods::finish_session(crashed);
    if !set_aside.is_empty() {
        state.report_error(&format!(
            "Roblox crashed soon after starting with new mods, so Quadra set them aside: {}. \
             You can turn them back on in Settings.",
            set_aside.join(", ")
        ));
    }
}

#[cfg(not(target_os = "windows"))]
fn second_launch(
    rosemary: &Path,
    app: &Path,
    prefix_directory: Option<&Path>,
    link: &str,
) -> Command {
    let mut command = Command::new(rosemary);
    command
        .arg(app)
        .arg(link)
        .env_remove(GIO_MODULES_VARIABLE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(prefix_directory) = prefix_directory {
        command.env("ROSEMARY_PREFIX", prefix_directory);
    }
    command
}

#[cfg(not(target_os = "windows"))]
fn rosemary_command(state: &AppState, client: Client, rosemary: &Path) -> anyhow::Result<Command> {
    let mut command = wrapped_command(&launch_wrapper_for(state, client), rosemary)?;
    command.env_remove(GIO_MODULES_VARIABLE);
    Ok(command)
}

#[cfg(not(target_os = "windows"))]
fn launch_wrapper_for(state: &AppState, client: Client) -> String {
    match client {
        Client::Player => state.launch_wrapper(),
        Client::Studio => state.studio_launch_wrapper(),
    }
}

#[cfg(not(target_os = "windows"))]
fn wrapped_command(wrapper: &str, rosemary: &Path) -> anyhow::Result<Command> {
    let words = launch_wrapper_words(wrapper)?;
    let Some((program, arguments)) = words.split_first() else {
        return Ok(Command::new(rosemary));
    };
    let mut command = Command::new(program);
    command.args(arguments).arg(rosemary);
    Ok(command)
}

#[cfg(not(target_os = "windows"))]
fn launch_wrapper_words(wrapper: &str) -> anyhow::Result<Vec<String>> {
    shlex::split(wrapper).context("The launch wrapper has a quote that's never closed.")
}

#[cfg(not(target_os = "windows"))]
fn end_when_quadra_ends(command: &mut Command) {
    let quadra = Pid::from_raw(std::process::id() as i32);

    unsafe {
        command.pre_exec(move || {
            set_pdeathsig(Signal::SIGTERM)?;

            if getppid() != quadra {
                _ = raise(Signal::SIGTERM);
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "windows"))]
fn video_memory_value(megabytes: u32) -> Option<String> {
    (megabytes > 0).then(|| megabytes.to_string())
}

#[cfg(target_os = "windows")]
fn video_memory_value(megabytes: u32) -> Option<String> {
    (megabytes > 0).then(|| megabytes.to_string())
}

#[cfg(not(target_os = "windows"))]
fn rosemary_environment(state: &AppState, client: Client) -> Vec<(String, String)> {
    let mut environment: Vec<(&str, String)> = Vec::new();

    if let Some(prefix_directory) = prefix::directory_for(&state.prefix()) {
        environment.push(("ROSEMARY_PREFIX", prefix_directory.display().to_string()));
        environment.push(("ROSEMARY_PREFIX_SETUP", "download".to_owned()));
    }

    if state.renderer() == Renderer::OpenGl {
        environment.push((VULKAN_DRIVERS_VARIABLE, "/dev/null".to_owned()));
        if let Some(swap_interval) = swap_interval_value(state.opengl_swap_interval()) {
            environment.push(("ROSEMARY_SWAP_INTERVAL", swap_interval.to_owned()));
        }
    } else {
        if let Some(presentation_mode) = presentation_mode_value(state.presentation_mode()) {
            environment.push((
                "ROSEMARY_METAL_PRESENTATION_MODE",
                presentation_mode.to_owned(),
            ));
        }
        if let Some(display_sync) = display_sync_value(state.display_sync()) {
            environment.push(("ROSEMARY_METAL_DISPLAY_SYNC", display_sync.to_owned()));
        }
        if let Some(device) = gpus::device_select_value(&state.gpu()) {
            environment.push(("MESA_VK_DEVICE_SELECT", device.to_owned()));
            environment.push(("MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE", "1".to_owned()));
        }
    }

    if let Some(megabytes) = video_memory_value(state.video_memory_mb()) {
        environment.push(("ROSEMARY_VIDEO_MEMORY_MB", megabytes));
    }

    if state.mangohud() {
        environment.push(("MANGOHUD", "1".to_owned()));
    }

    if state.refresh_rate() != USE_MONITOR_REFRESH_RATE {
        environment.push((
            "ROSEMARY_SCREEN_REFRESH_RATE",
            state.refresh_rate().to_string(),
        ));
    }

    if state.block_telemetry() {
        environment.push((telemetry::BLOCK_HOST_VARIABLE, telemetry::blocked_hosts()));
    }

    environment.push((
        "ROSEMARY_DECORATIONS",
        decorations_value(state.title_bar()).to_owned(),
    ));
    if let Some(menu) = menu_value(state.show_menu_bar()) {
        environment.push(("ROSEMARY_MENU", menu.to_owned()));
    }
    environment.push((
        "ROSEMARY_COMMAND_KEY",
        command_key_value(state.command_key(), state.ctrl_for_edit_shortcuts()),
    ));
    environment.push((
        "ROSEMARY_PLAIN_CTRL_CLICK",
        if state.plain_ctrl_click() { "1" } else { "0" }.to_owned(),
    ));
    if state.web_compositing() {
        environment.push(("WEBKIT_FORCE_COMPOSITING_MODE", "1".to_owned()));
    }

    let mut environment: Vec<(String, String)> = environment
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();

    let user_variables = match client {
        Client::Player => state.environment_variables(),
        Client::Studio => state.studio_environment_variables(),
    };
    environment.extend(
        user_variables
            .enabled()
            .map(|variable| (variable.name.clone(), variable.value.clone())),
    );

    environment
}

#[cfg(target_os = "windows")]
fn roblox_environment(state: &AppState, client: Client) -> Vec<(String, String)> {
    let mut environment: Vec<(&str, String)> = Vec::new();

    if state.renderer() == Renderer::OpenGl {
        environment.push(("ROBLOX_OPENGL", "1".to_owned()));
    }

    if let Some(megabytes) = video_memory_value(state.video_memory_mb()) {
        environment.push(("ROBLOX_VIDEO_MEMORY_MB", megabytes));
    }

    if state.block_telemetry() {
        environment.push((telemetry::BLOCK_HOST_VARIABLE, telemetry::blocked_hosts()));
    }

    environment.push((
        "ROBLOX_COMMAND_KEY",
        command_key_value(state.command_key(), state.ctrl_for_edit_shortcuts()),
    ));

    let mut environment: Vec<(String, String)> = environment
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();

    let user_variables = match client {
        Client::Player => state.environment_variables(),
        Client::Studio => state.studio_environment_variables(),
    };
    environment.extend(
        user_variables
            .enabled()
            .map(|variable| (variable.name.clone(), variable.value.clone())),
    );

    environment
}

#[cfg(not(target_os = "windows"))]
fn studio_arguments(state: &AppState, target: &StudioTarget) -> Vec<OsString> {
    match target {
        StudioTarget::StartPage => Vec::new(),
        StudioTarget::Link(link) => vec![PROTOCOL_STRING_ARGUMENT.into(), link.into()],
        StudioTarget::PlaceFile(place_file) => vec![
            "-task".into(),
            "EditFile".into(),
            "-localPlaceFile".into(),
            prefix::path_seen_from_macos(
                prefix::directory_for(&state.prefix()).as_deref(),
                place_file,
            )
            .into(),
        ],
    }
}

#[cfg(target_os = "windows")]
fn studio_arguments(state: &AppState, target: &StudioTarget) -> Vec<OsString> {
    let _ = state;
    match target {
        StudioTarget::StartPage => Vec::new(),
        StudioTarget::Link(link) => vec![PROTOCOL_STRING_ARGUMENT.into(), link.into()],
        StudioTarget::PlaceFile(place_file) => vec![
            "-task".into(),
            "EditFile".into(),
            "-localPlaceFile".into(),
            place_file.into(),
        ],
    }
}

#[cfg(not(target_os = "windows"))]
fn display_sync_value(on: bool) -> Option<&'static str> {
    on.then_some("1")
}

#[cfg(not(target_os = "windows"))]
fn presentation_mode_value(mode: PresentationMode) -> Option<&'static str> {
    match mode {
        PresentationMode::Default => None,
        PresentationMode::Immediate => Some("immediate"),
        PresentationMode::Fifo => Some("fifo"),
        PresentationMode::FifoRelaxed => Some("fifo_relaxed"),
        PresentationMode::Mailbox => Some("mailbox"),
    }
}

#[cfg(not(target_os = "windows"))]
fn swap_interval_value(interval: SwapInterval) -> Option<&'static str> {
    match interval {
        SwapInterval::Default => None,
        SwapInterval::Immediate => Some("0"),
        SwapInterval::VSync => Some("1"),
        SwapInterval::AdaptiveVSync => Some("-1"),
    }
}

#[cfg(not(target_os = "windows"))]
fn decorations_value(title_bar: TitleBar) -> &'static str {
    match title_bar {
        TitleBar::MacStyle => "client",
        TitleBar::System => "server",
    }
}

#[cfg(not(target_os = "windows"))]
fn menu_value(show_menu_bar: bool) -> Option<&'static str> {
    (!show_menu_bar).then_some("none")
}

#[cfg(target_os = "windows")]
fn command_key_value(command_key: CommandKey, ctrl_for_edit_shortcuts: bool) -> String {
    let key = match command_key {
        CommandKey::Super => "super",
        CommandKey::Ctrl => "ctrl",
        CommandKey::Alt => "alt",
    };
    if ctrl_for_edit_shortcuts && command_key != CommandKey::Ctrl {
        format!("{key}+ctrl:edit")
    } else {
        key.to_owned()
    }
}

#[cfg(not(target_os = "windows"))]
fn command_key_value(command_key: CommandKey, ctrl_for_edit_shortcuts: bool) -> String {
    let key = match command_key {
        CommandKey::Super => "super",
        CommandKey::Ctrl => "ctrl",
        CommandKey::Alt => "alt",
    };
    if ctrl_for_edit_shortcuts && command_key != CommandKey::Ctrl {
        format!("{key}+ctrl:edit")
    } else {
        key.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn only_a_hidden_menu_bar_sets_the_rosemary_menu() {
        assert_eq!(menu_value(true), None);
        assert_eq!(menu_value(false), Some("none"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn only_a_limited_frame_rate_sets_the_rosemary_display_sync() {
        assert_eq!(display_sync_value(false), None);
        assert_eq!(display_sync_value(true), Some("1"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn only_a_chosen_video_memory_is_sent_to_rosemary() {
        assert_eq!(video_memory_value(0), None);
        assert_eq!(video_memory_value(2048).as_deref(), Some("2048"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn a_link_for_running_roblox_launches_its_app_again_in_the_same_prefix() {
        let command = second_launch(
            Path::new("/rosemary"),
            Path::new("/RobloxPlayer.app"),
            Some(Path::new("/prefix")),
            "roblox://single-sign-on/login",
        );

        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["/RobloxPlayer.app", "roblox://single-sign-on/login"]
        );
        assert!(command.get_envs().any(|(name, value)| {
            name == "ROSEMARY_PREFIX" && value == Some("/prefix".as_ref())
        }));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn splits_the_wrapper_like_a_shell() {
        assert_eq!(
            launch_wrapper_words("gamemoderun gamescope -f -W 1920 --").unwrap(),
            ["gamemoderun", "gamescope", "-f", "-W", "1920", "--"]
        );
        assert_eq!(
            launch_wrapper_words("\"/opt/my tools/run\" 'a b'").unwrap(),
            ["/opt/my tools/run", "a b"]
        );
        assert!(launch_wrapper_words("").unwrap().is_empty());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn reports_an_unclosed_quote() {
        assert!(launch_wrapper_words("gamescope \"-f").is_err());
        assert!(launch_wrapper_problem("gamescope \"-f").is_some());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn an_empty_wrapper_has_no_problem() {
        assert_eq!(launch_wrapper_problem(""), None);
        assert_eq!(launch_wrapper_problem("   "), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn reports_no_launch_wrapper_problem_on_windows() {
        assert_eq!(launch_wrapper_problem(""), None);
        assert_eq!(launch_wrapper_problem("anything"), None);
    }
}
