//! A trial of Slint as the user interface of the app: a live terminal, extra keys
//! and settings in Arabic. See README.md for what it is meant to find out.
#![cfg(target_os = "android")]

mod surface;
mod terminal;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, GraphicsAPI, RenderingState};

use surface::Surface;
use terminal::Terminal;

slint::include_modules!();

const TEXT_SIZE: f32 = 32.0;
/// What the text field holds between two edits.
const PLACEHOLDER: &str = "  ";

/// Prints what the notes in README.md are based on.
#[derive(Default)]
struct Statistics {
    since: Option<Instant>,
    terminal: Vec<Duration>,
    frames: Vec<Duration>,
}

impl Statistics {
    fn add(&mut self, terminal: Option<Duration>, frame: Duration) {
        let since = *self.since.get_or_insert_with(Instant::now);
        self.terminal.extend(terminal);
        self.frames.push(frame);
        if since.elapsed() < Duration::from_secs(5) {
            return;
        }
        let summary = |times: &mut Vec<Duration>| {
            times.sort();
            let at = |share: usize| times.get(times.len() * share / 100).copied();
            format!("{}: median {:?}, 95% {:?}", times.len(), at(50), at(95))
        };
        eprintln!(
            "frames {}; terminal {}",
            summary(&mut self.frames),
            summary(&mut self.terminal)
        );
        *self = Self::default();
    }
}

#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let home = app
        .internal_data_path()
        .map_or("/".to_owned(), |path| path.to_string_lossy().into_owned());
    slint::android::init(app).unwrap();
    // The renderer of the terminal needs OpenGL ES 3.0. Slint prefers Vulkan.
    slint::BackendSelector::new()
        .require_opengl_es_with_version(3, 0)
        .select()
        .unwrap();

    let window = MainWindow::new().unwrap();
    let dirty = Arc::new(AtomicBool::new(true));
    let wake = {
        let window = window.as_weak();
        let dirty = dirty.clone();
        move || {
            // Output arrives faster than frames
            if !dirty.swap(true, Ordering::AcqRel) {
                let _ = window.upgrade_in_event_loop(|window| window.window().request_redraw());
            }
        }
    };
    let terminal = Rc::new(Terminal::start(&home, TEXT_SIZE, Arc::new(wake)).unwrap());

    connect_input(&window, &terminal);
    connect_rendering(&window, &terminal, dirty);
    window.on_setting(|name, value| eprintln!("setting {name}={value:?}"));
    window.run().unwrap();
}

fn connect_input(window: &MainWindow, terminal: &Rc<Terminal>) {
    let take_control = {
        let window = window.as_weak();
        move || {
            let window = window.unwrap();
            let down = window.get_control_down();
            window.set_control_down(false);
            down
        }
    };

    window.on_text_edited({
        let (window, terminal) = (window.as_weak(), terminal.clone());
        let take_control = take_control.clone();
        move |text| {
            eprintln!("edited {text:?}");
            let kept = text
                .bytes()
                .zip(PLACEHOLDER.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            for _ in kept..PLACEHOLDER.len() {
                terminal.write(b"\x7f");
            }
            let typed = &text[kept..];
            if !typed.is_empty() {
                terminal.type_text(typed, take_control());
            }
            window.unwrap().set_pending_text(PLACEHOLDER.into());
        }
    });
    window.on_key({
        let terminal = terminal.clone();
        let take_control = take_control.clone();
        move |key| {
            eprintln!("key {key:?}");
            terminal.key(&key, &take_control)
        }
    });
    window.on_extra_key({
        let terminal = terminal.clone();
        move |name| terminal.extra_key(&name, take_control())
    });
    window.on_scrolled({
        let (window, terminal) = (window.as_weak(), terminal.clone());
        move |rows| {
            terminal.scroll(rows);
            window.unwrap().window().request_redraw();
        }
    });
}

fn connect_rendering(window: &MainWindow, terminal: &Rc<Terminal>, dirty: Arc<AtomicBool>) {
    let size = {
        let window = window.as_weak();
        move || {
            let window = window.unwrap();
            let scale = window.window().scale_factor();
            let pixels = |length: f32| (length * scale).floor().max(0.0) as u32;
            (
                pixels(window.get_terminal_width()),
                pixels(window.get_terminal_height()),
            )
        }
    };
    window.on_terminal_resized({
        let (terminal, size, dirty) = (terminal.clone(), size.clone(), dirty.clone());
        move || {
            let (width, height) = size();
            terminal.resize(width, height);
            dirty.store(true, Ordering::Release);
        }
    });

    let surface: RefCell<Option<Surface>> = RefCell::new(None);
    let statistics = RefCell::new(Statistics::default());
    let started = RefCell::new((Instant::now(), None));
    let (weak, terminal) = (window.as_weak(), terminal.clone());
    let notifier = move |state, api: &GraphicsAPI| match (state, api) {
        (RenderingState::RenderingSetup, GraphicsAPI::NativeOpenGL { get_proc_address }) => {
            match Surface::new(get_proc_address) {
                Ok(new) => *surface.borrow_mut() = Some(new),
                Err(error) => eprintln!("no terminal surface: {error}"),
            }
            terminal.forget_glyphs();
            dirty.store(true, Ordering::Release);
        }
        (RenderingState::RenderingSetup, _) => eprintln!("Slint does not use OpenGL"),
        (RenderingState::BeforeRendering, _) => {
            let start = Instant::now();
            let mut drawn = None;
            let (width, height) = size();
            if let Some(surface) = surface.borrow_mut().as_mut() {
                if width > 0 && height > 0 && dirty.swap(false, Ordering::AcqRel) {
                    if let Some(image) = terminal.draw(surface, width, height) {
                        weak.unwrap().set_terminal(image);
                    }
                    drawn = Some(start.elapsed());
                }
            }
            *started.borrow_mut() = (start, drawn);
        }
        (RenderingState::AfterRendering, _) => {
            let (start, drawn) = *started.borrow();
            statistics.borrow_mut().add(drawn, start.elapsed());
        }
        (RenderingState::RenderingTeardown, _) => {
            surface.borrow_mut().take();
        }
        _ => {}
    };
    window
        .window()
        .set_rendering_notifier(notifier)
        .expect("the Skia renderer has notifiers");
}
