//! Shizuku Relay — Android. App logic in Rust. One NativeActivity.
//!
//! UI: android-activity + winit(Android) + egui + egui-winit + egui_glow +
//! glow (GLES2). No XML layouts, no Jetpack Compose, no Kotlin business logic.
//!
//! NOTE: builds on Android only; `android_main` is the winit+android-activity
//! glue entry point. Nothing here runs on desktop.

mod app;
mod exec;
mod platform;
mod protocol;
mod relay;
mod settings;
mod shizuku;
mod theme;
mod update;

use app::RelayApp;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

use glutin::config::ConfigTemplateBuilder;
use glutin::context::{
    ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, Version,
};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::surface::{GlSurface, Surface, SurfaceAttributesBuilder, WindowSurface};
use glow::HasContext;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

/// winit's android-activity re-export. We also depend on android-activity.
pub use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid;

struct Gl {
    display: Display,
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    painter: egui_glow::Painter,
    gl: Arc<glow::Context>,
}

struct AndroidRelayApp {
    app: RelayApp,
    window: Option<Arc<Window>>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    gl: Option<Gl>,
    shizuku_tick: u32,
    last_redraw: std::time::Instant,
}

impl AndroidRelayApp {
    fn new(settings_dir: PathBuf) -> Self {
        AndroidRelayApp {
            app: RelayApp::new(settings_dir),
            window: None,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            gl: None,
            shizuku_tick: 0,
            last_redraw: std::time::Instant::now(),
        }
    }

    fn ensure_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let window = Arc::new(
            event_loop
                .create_window(WindowAttributes::default().with_title("Shizuku Relay"))
                .expect("create window"),
        );

        // --- GL setup (GLES2) ---
        let raw_display = event_loop.display_handle().expect("display handle").as_raw();
        let display = unsafe { Display::new(raw_display, DisplayApiPreference::Egl) }
            .expect("create EGL display");

        let template = ConfigTemplateBuilder::new()
            .with_alpha_size(8)
            .with_depth_size(0)
            .with_stencil_size(0);
        let config = unsafe { display.find_configs(template.build()) }
            .expect("find configs")
            .next()
            .expect("a GL config");

        let raw_window = window.window_handle().expect("window handle").as_raw();
        let (w, h): (u32, u32) = window.inner_size().into();
        let (nw, nh) = (
            NonZeroU32::new(w.max(1)).unwrap(),
            NonZeroU32::new(h.max(1)).unwrap(),
        );

        let surface_attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(raw_window, nw, nh);
        let surface = unsafe { display.create_window_surface(&config, &surface_attrs) }
            .expect("create window surface");

        // GLES2 context.
        let context_attrs = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(2, 0))))
            .build(Some(raw_window));
        let not_current = unsafe { display.create_context(&config, &context_attrs) }
            .expect("create GL context");
        let context = not_current.make_current(&surface).expect("make current");

        let gl = unsafe {
            glow::Context::from_loader_function(|s| {
                let cs = std::ffi::CString::new(s).unwrap();
                display.get_proc_address(cs.as_c_str()) as *const _
            })
        };
        let gl = Arc::new(gl);

        let painter = egui_glow::Painter::new(gl.clone(), "", None, false).expect("egui painter");

        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            None,
            None,
            None,
        );

        self.window = Some(window);
        self.egui_state = Some(egui_state);
        self.gl = Some(Gl { display, context, surface, painter, gl });
        self.app.refresh_shizuku();
    }

    fn render(&mut self) {
        let (window, egui_state, gl_state) = match (&self.window, &mut self.egui_state, &mut self.gl) {
            (Some(w), Some(s), Some(g)) => (w.clone(), s, g),
            _ => return,
        };

        let raw_input = egui_state.take_egui_input(window.as_ref());
        let app = &mut self.app;
        let full_output = self.egui_ctx.run(raw_input, |ctx| app.ui(ctx));

        egui_state.handle_platform_output(window.as_ref(), full_output.platform_output.clone());

        let size = window.inner_size();
        let (pw, ph) = (size.width, size.height);
        let ppp = full_output.pixels_per_point;
        let clipped = self.egui_ctx.tessellate(full_output.shapes.clone(), ppp);

        // clear
        unsafe {
            gl_state.gl.viewport(0, 0, pw as i32, ph as i32);
            gl_state.gl.clear_color(0.043, 0.051, 0.063, 1.0);
            gl_state.gl.clear(glow::COLOR_BUFFER_BIT);
        }

        gl_state.painter.paint_and_update_textures(
            [pw, ph],
            ppp,
            &clipped,
            &full_output.textures_delta,
        );

        let _ = gl_state.surface.swap_buffers(&gl_state.context);
    }

    fn resize(&mut self, w: u32, h: u32) {
        if let Some(g) = &mut self.gl {
            if let (Some(nw), Some(nh)) = (NonZeroU32::new(w.max(1)), NonZeroU32::new(h.max(1))) {
                g.surface.resize(&g.context, nw, nh);
            }
        }
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}

impl ApplicationHandler for AndroidRelayApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.ensure_window(event_loop);
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Drop GL surface resources on Android suspension; recreate on resume.
        self.gl = None;
        self.window = None;
        self.egui_state = None;
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Feed egui.
        if let (Some(w), Some(s)) = (&self.window, &mut self.egui_state) {
            let _ = s.on_window_event(w.as_ref(), &event);
        }

        match event {
            WindowEvent::CloseRequested => {}
            WindowEvent::Resized(sz) => self.resize(sz.width, sz.height),
            WindowEvent::RedrawRequested => self.render(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        // Drain relay events (all logic in Rust).
        self.app.drain_events();

        // Refresh Shizuku state about every 30 s (250 ms repaint cadence).
        self.shizuku_tick = self.shizuku_tick.wrapping_add(1);
        if self.shizuku_tick % 120 == 0 {
            self.app.refresh_shizuku();
        }

        // 4 FPS idle redraw: relay status and clocks stay fresh without
        // burning the battery on a continuous 60 FPS loop.
        if self.last_redraw.elapsed() >= std::time::Duration::from_millis(250) {
            self.last_redraw = std::time::Instant::now();
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            self.last_redraw + std::time::Duration::from_millis(250),
        ));
    }
}

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("RustRelay"),
    );

    // JNI init + cache app-class GlobalRef on the main thread.
    platform::init_vm();
    platform::cache_shizuku_bridge();

    let settings_dir = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/data/com.shizukurelay/files"));

    let event_loop = EventLoop::builder()
        .with_android_app(app)
        .build()
        .expect("build event loop");

    let mut relay_app = AndroidRelayApp::new(settings_dir);
    let _ = event_loop.run_app(&mut relay_app);
}
