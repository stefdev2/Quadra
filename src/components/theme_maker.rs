use crate::backend::theme_maker::{self, Rgba, ThemeMaker, animation_names};
use crate::state::AppState;
use adw::prelude::*;
use gtk::{gdk, gio};
use std::cell::RefCell;
use std::rc::Rc;

const RADIUS_MAX: f64 = 48.0;
const ANIMATION_COLOURS: usize = 3;

struct Controls {
    name: gtk::Entry,
    colours: Vec<gtk::ColorDialogButton>,
    radius: gtk::SpinButton,
    font: gtk::Entry,
    background: gtk::Entry,
    animation: gtk::ComboBoxText,
    animation_colours: Vec<AnimationColour>,
}

struct AnimationColour {
    button: gtk::ColorDialogButton,
    red: gtk::SpinButton,
    green: gtk::SpinButton,
    blue: gtk::SpinButton,
}

fn labelled_row<W: IsA<gtk::Widget>>(label: &str, widget: &W) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_hexpand(true);
    row.set_valign(gtk::Align::Center);
    let title = gtk::Label::builder()
        .label(label)
        .halign(gtk::Align::Start)
        .hexpand(true)
        .build();
    row.append(&title);
    row.append(widget);
    row
}

impl Controls {
    fn build(content: &gtk::Box, default: &ThemeMaker) -> Self {
        let name = gtk::Entry::builder()
            .text(&default.name)
            .placeholder_text("Theme name")
            .build();
        content.append(&labelled_row("Name", &name));

        let mut colours = Vec::new();
        let definitions = [
            ("Window", default.window),
            ("Card", default.card),
            ("Border", default.border),
            ("Strong border", default.strong_border),
            ("Text", default.text),
            ("Dimmed text", default.dimmed),
            ("Accent", default.accent),
            ("On accent", default.on_accent),
            ("Accent text", default.accent_text),
            ("Raised button", default.raised),
            ("Hovered button", default.hovered),
            ("Pressed button", default.pressed),
            ("Field", default.field),
            ("Dialog", default.dialog),
            ("Shade", default.shade),
            ("Title bar", default.title_bar),
            ("Destructive", default.destructive),
            ("Success", default.success),
            ("Warning", default.warning),
        ];
        for (title, colour) in definitions {
            let dialog = gtk::ColorDialog::builder()
                .modal(true)
                .with_alpha(true)
                .build();
            let button = gtk::ColorDialogButton::builder()
                .rgba(&gdk::RGBA::from(colour))
                .dialog(&dialog)
                .build();
            content.append(&labelled_row(title, &button));
            colours.push(button);
        }

        let radius_adj = gtk::Adjustment::builder()
            .lower(0.0)
            .upper(RADIUS_MAX)
            .step_increment(1.0)
            .value(f64::from(default.radius))
            .build();
        let radius = gtk::SpinButton::builder().adjustment(&radius_adj).build();
        radius.set_tooltip_text(Some("Button roundness in pixels"));
        let radius_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        radius_row.set_hexpand(true);
        radius_row.set_valign(gtk::Align::Center);
        let radius_label = gtk::Label::builder()
            .label("Button roundness")
            .halign(gtk::Align::Start)
            .hexpand(true)
            .build();
        radius_row.append(&radius_label);
        radius_row.append(&radius);
        content.append(&radius_row);

        let font = gtk::Entry::builder()
            .text(&default.font)
            .placeholder_text("Interface font family")
            .build();
        content.append(&labelled_row("Interface font", &font));

        let background = gtk::Entry::builder()
            .text(&default.background)
            .placeholder_text("Colour or gradient")
            .build();
        content.append(&labelled_row("Background", &background));

        let names = animation_names();
        let animation = gtk::ComboBoxText::new();
        for name in &names {
            animation.append_text(name);
        }
        let position = names
            .iter()
            .position(|name| name == &default.animation)
            .unwrap_or(0);
        animation.set_active(Some(position as u32));
        content.append(&labelled_row("Background animation", &animation));

        let mut animation_colours = Vec::new();
        for index in 0..ANIMATION_COLOURS {
            let (container, row) = animation_colour_row(default.animation_colors[index]);
            content.append(&container);
            animation_colours.push(row);
        }

        Self {
            name,
            colours,
            radius,
            font,
            background,
            animation,
            animation_colours,
        }
    }
}

fn animation_colour_row(colour: Rgba) -> (gtk::Box, AnimationColour) {
    let container = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    container.set_valign(gtk::Align::Center);
    container.set_hexpand(true);

    let dialog = gtk::ColorDialog::builder()
        .modal(true)
        .with_alpha(true)
        .build();
    let button = gtk::ColorDialogButton::builder()
        .rgba(&gdk::RGBA::from(colour))
        .dialog(&dialog)
        .build();
    container.append(&button);

    let channel = |_label: &str, value: f64| -> gtk::SpinButton {
        let adj = gtk::Adjustment::builder()
            .lower(0.0)
            .upper(255.0)
            .step_increment(1.0)
            .value(value)
            .build();
        gtk::SpinButton::builder().adjustment(&adj).build()
    };
    let red = channel("R", f64::from(colour.0) * 255.0);
    let green = channel("G", f64::from(colour.1) * 255.0);
    let blue = channel("B", f64::from(colour.2) * 255.0);
    container.append(&red);
    container.append(&green);
    container.append(&blue);

    let sync_sliders = {
        let red = red.clone();
        let green = green.clone();
        let blue = blue.clone();
        move |button: &gtk::ColorDialogButton| {
            let color = button.rgba();
            red.set_value(f64::from(color.red()) * 255.0);
            green.set_value(f64::from(color.green()) * 255.0);
            blue.set_value(f64::from(color.blue()) * 255.0);
        }
    };
    button.connect_rgba_notify(sync_sliders);

    let red_rc = Rc::new(red.clone());
    let green_rc = Rc::new(green.clone());
    let blue_rc = Rc::new(blue.clone());
    let button_rc = Rc::new(button.clone());
    let sync_color = move |_spinner: &gtk::SpinButton| {
        let color = gdk::RGBA::new(
            red_rc.value() as f32 / 255.0,
            green_rc.value() as f32 / 255.0,
            blue_rc.value() as f32 / 255.0,
            1.0,
        );
        button_rc.set_rgba(&color);
    };
    red.connect_value_notify(sync_color.clone());
    green.connect_value_notify(sync_color.clone());
    blue.connect_value_notify(sync_color);

    let row = AnimationColour {
        button,
        red,
        green,
        blue,
    };
    (container, row)
}

pub fn new_theme_button(state: &AppState) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title("Make new theme")
        .subtitle("Design a theme and save it as a .quadratheme file")
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("emblem-new-symbolic"));
    let state = state.clone();
    row.connect_activated(move |row| {
        let parent = row.root().and_downcast::<gtk::Window>();
        open_theme_maker(&parent, &state);
    });
    row
}

fn open_theme_maker(parent: &Option<gtk::Window>, state: &AppState) {
    let window = gtk::Window::builder()
        .title("New theme")
        .modal(true)
        .resizable(true)
        .default_width(700)
        .default_height(800)
        .build();
    window.set_decorated(true);
    if let Some(parent) = parent {
        window.set_transient_for(Some(parent));
    }

    let provider = gtk::CssProvider::new();
    provider.load_from_string("window.theme-maker { box-shadow: 0 0 0 1px #344458; }");
    let display = gdk::Display::default().unwrap();
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    window.add_css_class("theme-maker");

    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    scrolled.set_child(Some(&content));
    window.set_child(Some(&scrolled));

    let default = ThemeMaker::default();
    let controls = Rc::new(RefCell::new(Controls::build(&content, &default)));

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    buttons.set_valign(gtk::Align::Center);
    buttons.set_margin_top(6);

    let apply_button = gtk::Button::builder()
        .label("Apply to Quadra")
        .css_classes(["suggested-action"])
        .build();
    let export_button = gtk::Button::builder().label("Export…").build();
    let new_animation_button = gtk::Button::builder().label("New animation…").build();
    let reset_button = gtk::Button::builder().label("Reset").build();
    buttons.append(&apply_button);
    buttons.append(&export_button);
    buttons.append(&new_animation_button);
    buttons.append(&reset_button);
    content.append(&buttons);

    let close_window = {
        let window_close = window.clone();
        move || window_close.close()
    };

    let parent_owned = parent.as_ref().cloned();
    let parent_export = parent_owned.clone();

    let read = |controls: &Controls| -> ThemeMaker {
        let mut maker = ThemeMaker::default();
        maker.name = controls.name.text().to_string();
        for (key, button) in [
            "window",
            "card",
            "border",
            "strong-border",
            "text",
            "dimmed",
            "accent",
            "on-accent",
            "accent-text",
            "raised",
            "hovered",
            "pressed",
            "field",
            "dialog",
            "shade",
            "title-bar",
            "destructive",
            "success",
            "warning",
        ]
        .iter()
        .zip(&controls.colours)
        {
            let color = Rgba::from(button.rgba());
            match *key {
                "window" => maker.window = color,
                "card" => maker.card = color,
                "border" => maker.border = color,
                "strong-border" => maker.strong_border = color,
                "text" => maker.text = color,
                "dimmed" => maker.dimmed = color,
                "accent" => maker.accent = color,
                "on-accent" => maker.on_accent = color,
                "accent-text" => maker.accent_text = color,
                "raised" => maker.raised = color,
                "hovered" => maker.hovered = color,
                "pressed" => maker.pressed = color,
                "field" => maker.field = color,
                "dialog" => maker.dialog = color,
                "shade" => maker.shade = color,
                "title-bar" => maker.title_bar = color,
                "destructive" => maker.destructive = color,
                "success" => maker.success = color,
                "warning" => maker.warning = color,
                _ => {}
            }
        }
        maker.radius = controls.radius.value() as f32;
        maker.font = controls.font.text().to_string();
        maker.background = controls.background.text().to_string();
        let active = controls.animation.active();
        if let Some(index) = active {
            let names = animation_names();
            if let Some(name) = names.get(index as usize) {
                maker.animation = name.clone();
            }
        }
        maker.animation_colors = controls
            .animation_colours
            .iter()
            .map(|colour| Rgba::from(colour.button.rgba()))
            .collect();
        maker
    };

    let write = |controls: &Controls, maker: &ThemeMaker| {
        controls.name.set_text(&maker.name);
        let keys = [
            "window",
            "card",
            "border",
            "strong-border",
            "text",
            "dimmed",
            "accent",
            "on-accent",
            "accent-text",
            "raised",
            "hovered",
            "pressed",
            "field",
            "dialog",
            "shade",
            "title-bar",
            "destructive",
            "success",
            "warning",
        ];
        for (key, button) in keys.iter().zip(&controls.colours) {
            let color = gdk::RGBA::from(match *key {
                "window" => maker.window,
                "card" => maker.card,
                "border" => maker.border,
                "strong-border" => maker.strong_border,
                "text" => maker.text,
                "dimmed" => maker.dimmed,
                "accent" => maker.accent,
                "on-accent" => maker.on_accent,
                "accent-text" => maker.accent_text,
                "raised" => maker.raised,
                "hovered" => maker.hovered,
                "pressed" => maker.pressed,
                "field" => maker.field,
                "dialog" => maker.dialog,
                "shade" => maker.shade,
                "title-bar" => maker.title_bar,
                "destructive" => maker.destructive,
                "success" => maker.success,
                "warning" => maker.warning,
                _ => Rgba(0.0, 0.0, 0.0, 1.0),
            });
            button.set_rgba(&color);
        }
        controls.radius.set_value(f64::from(maker.radius));
        controls.font.set_text(&maker.font);
        controls.background.set_text(&maker.background);
        let names = animation_names();
        let position = names
            .iter()
            .position(|name| name == &maker.animation)
            .unwrap_or(0);
        controls.animation.set_active(Some(position as u32));
        for (index, colour) in controls.animation_colours.iter().enumerate() {
            if let Some(color) = maker.animation_colors.get(index) {
                let rgba = gdk::RGBA::from(*color);
                colour.button.set_rgba(&rgba);
                colour.red.set_value(f64::from(rgba.red()) * 255.0);
                colour.green.set_value(f64::from(rgba.green()) * 255.0);
                colour.blue.set_value(f64::from(rgba.blue()) * 255.0);
            }
        }
    };

    let apply_controls = controls.clone();
    let apply_state = state.clone();
    apply_button.connect_clicked(move |_| {
        let maker = read(&apply_controls.borrow());
        if let Err(error) = theme_maker::apply(&apply_state, &maker) {
            apply_state.report_error(&format!("Couldn't apply the theme: {error:#}"));
        } else {
            close_window();
        }
    });

    let export_controls = controls.clone();
    let export_state = state.clone();
    export_button.connect_clicked(move |_| {
        let export_state = export_state.clone();
        let parent = parent_export.clone();
        let maker = read(&export_controls.borrow());
        let filter = gtk::FileFilter::new();
        filter.add_suffix(theme_maker::THEME_EXTENSION);
        let dialog = gtk::FileDialog::builder()
            .modal(true)
            .default_filter(&filter)
            .initial_name(format!("{}.{}", maker.name, theme_maker::THEME_EXTENSION))
            .build();
        if let Some(window) = parent {
            dialog.save(Some(&window), gio::Cancellable::NONE, move |result| {
                if let Ok(file) = result {
                    if let Some(path) = file.path() {
                        if let Err(error) = theme_maker::export(&maker, &path) {
                            export_state
                                .report_error(&format!("Couldn't export the theme: {error:#}"));
                        }
                    }
                }
            });
        }
    });

    let reset_controls = controls.clone();
    reset_button.connect_clicked(move |_| {
        write(&reset_controls.borrow(), &ThemeMaker::default());
    });

    let new_animation_state = state.clone();
    new_animation_button.connect_clicked(move |_| {
        new_animation(parent_owned.clone(), &new_animation_state, controls.clone());
    });

    window.present();
}

fn new_animation(parent: Option<gtk::Window>, state: &AppState, controls: Rc<RefCell<Controls>>) {
    let window = gtk::Window::builder()
        .title("New background animation")
        .modal(true)
        .default_width(700)
        .default_height(500)
        .build();
    window.set_decorated(true);
    if let Some(parent) = &parent {
        window.set_transient_for(Some(parent));
    }

    let window_close = window.clone();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);

    let name = gtk::Entry::builder()
        .placeholder_text("Animation name (e.g. my-wave)")
        .build();
    let name_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    name_row.set_hexpand(true);
    name_row.set_valign(gtk::Align::Center);
    let name_label = gtk::Label::builder()
        .label("Name")
        .halign(gtk::Align::Start)
        .hexpand(true)
        .build();
    name_row.append(&name_label);
    name_row.append(&name);
    content.append(&name_row);

    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let code = gtk::TextView::builder()
        .monospace(true)
        .vexpand(true)
        .build();
    code.set_editable(true);
    code.set_cursor_visible(true);
    code.buffer()
        .set_text(include_str!("../../data/animations/waves.glsl"));
    scrolled.set_child(Some(&code));
    content.append(&scrolled);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let create_button = gtk::Button::builder().label("Create").build();
    let cancel_button = gtk::Button::builder().label("Cancel").build();
    buttons.append(&create_button);
    buttons.append(&cancel_button);
    content.append(&buttons);

    let controls_c = controls.clone();
    let state_c = state.clone();
    create_button.connect_clicked(move |_| {
        let name = name.text().to_string();
        let buffer = code.buffer();
        let start = buffer.start_iter();
        let end = buffer.end_iter();
        let code = buffer.text(&start, &end, false);
        match theme_maker::create_animation(&name, &code) {
            Ok(()) => {
                let names = animation_names();
                controls_c.borrow().animation.remove_all();
                for name in &names {
                    controls_c.borrow().animation.append_text(name);
                }
                if let Some(position) = names.iter().position(|n| n == &name) {
                    controls_c
                        .borrow()
                        .animation
                        .set_active(Some(position as u32));
                }
                window_close.close();
            }
            Err(error) => state_c.report_error(&format!("Couldn't create animation: {error:#}")),
        }
    });

    let window_c = window.clone();
    cancel_button.connect_clicked(move |_| {
        window_c.close();
    });

    window.set_child(Some(&content));
    window.present();
}
