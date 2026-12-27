use crate::raster::Raster;
use egui::{Context, Id, Pos2, ViewportBuilder, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

pub trait Program {
    fn update(&mut self, ui: &mut egui::Ui);
    fn exit(&mut self) {}
}
type Make = Box<dyn FnOnce(&Context) -> Box<dyn Program>>;

enum Event {
    Repaint(Instant),
    Access(accesskit_winit::Event),
}
impl From<accesskit_winit::Event> for Event {
    fn from(e: accesskit_winit::Event) -> Self {
        Event::Access(e)
    }
}

struct Open {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    input: egui_winit::State,
    info: ViewportInfo,
    actions: Vec<egui_winit::ActionRequested>,
    raster: Raster,
    program: Box<dyn Program>,
    size: (u32, u32),
    step: Duration,
    last: Instant,
    next: Option<Instant>,
    late: Option<Instant>,
    pointer: Option<Pos2>,
    under: Option<Vec<u64>>,
    asked: bool,
    full: bool,
    shown: bool,
}

struct Shell {
    ctx: Context,
    proxy: EventLoopProxy<Event>,
    builder: ViewportBuilder,
    make: Option<Make>,
    open: Option<Open>,
    error: Option<String>,
}

pub fn run(builder: ViewportBuilder, make: impl FnOnce(&Context) -> Box<dyn Program> + 'static) -> Result<(), String> {
    if cfg!(all(unix, not(target_os = "macos"))) && ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"].iter().all(|v| std::env::var_os(v).is_none_or(|v| v.is_empty())) {
        crate::lang::choose(&crate::ui::Settings::load().lang);
        return Err(crate::lang::tr("Aucun écran graphique : lancez GigaLite depuis un bureau, ou ajoutez -q pour travailler sans fenêtre").into());
    }
    let l = EventLoop::<Event>::with_user_event().build().map_err(|e| e.to_string())?;
    let ctx = Context::default();
    ctx.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
    let proxy = l.create_proxy();
    let p = std::sync::Mutex::new(l.create_proxy());
    ctx.set_request_repaint_callback(move |r| {
        let _ = p.lock().unwrap().send_event(Event::Repaint(Instant::now() + r.delay.min(Duration::from_secs(86_400))));
    });
    let mut s = Shell { ctx, proxy, builder, make: Some(Box::new(make)), open: None, error: None };
    l.run_app(&mut s).map_err(|e| e.to_string())?;
    s.error.map_or(Ok(()), Err)
}

#[cfg(windows)]
fn announce(w: &Window) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) else { return };
    let h = Some(HWND(h.hwnd.get() as *mut _));
    unsafe {
        let d = GetDC(h);
        if !d.is_invalid() {
            let _ = BitBlt(d, 0, 0, 1, 1, Some(d), 0, 0, SRCCOPY);
            ReleaseDC(h, d);
        }
    }
}
#[cfg(not(windows))]
fn announce(_: &Window) {}

const PAUSE: Duration = Duration::from_millis(80);

fn tracking() -> Id {
    Id::unique("suit le pointeur")
}
pub fn track_pointer(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(tracking(), true));
}
fn under(ctx: &Context, p: Option<Pos2>) -> Option<Vec<u64>> {
    let Some(p) = p else { return Some(vec![]) };
    let near = ctx.global_style().interaction.interact_radius.powi(2);
    let mut ids = vec![];
    let clear = ctx.viewport_for(ViewportId::ROOT, |v| {
        v.prev_pass.widgets.layers().flat_map(|l| l.1).all(|w| {
            let d = w.interact_rect.distance_sq_to_pos(p);
            if d <= near {
                ids.push(w.id.value());
            }
            d == 0.0 || d > near || !w.sense.interactive()
        })
    });
    ids.sort_unstable();
    clear.then_some(ids)
}
pub fn before_frame(ctx: &Context, p: Option<Pos2>) -> Option<Vec<u64>> {
    ctx.data_mut(|d| d.remove::<bool>(tracking()));
    under(ctx, p)
}
pub fn still(ctx: &Context, before: &Option<Vec<u64>>, p: Pos2) -> bool {
    before.is_some()
        && !ctx.input(|i| i.pointer.any_down())
        && !egui::Popup::is_any_open(ctx)
        && !ctx.data(|d| d.get_temp::<bool>(tracking())).unwrap_or(false)
        && under(ctx, Some(p)) == *before
}

impl Shell {
    fn create(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let icon = self.builder.icon.take();
        let window = Arc::new(egui_winit::create_window(&self.ctx, el, &self.builder.clone().with_visible(false)).map_err(|e| e.to_string())?);
        if let Some(i) = icon.and_then(|i| winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height).ok()) {
            #[cfg(windows)]
            winit::platform::windows::WindowExtWindows::set_taskbar_icon(&*window, Some(i.clone()));
            window.set_window_icon(Some(i));
        }
        let c = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&c, window.clone()).map_err(|e| e.to_string())?;
        let mut input = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, el, Some(window.scale_factor() as f32), window.theme(), Some(8192));
        input.init_accesskit(el, &window, self.proxy.clone());
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.ctx, &window, true);
        let hz = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).unwrap_or(60_000).max(30_000);
        let program = self.make.take().ok_or("fenêtre déjà créée")?(&self.ctx);
        let now = Instant::now();
        self.open = Some(Open { window, surface, input, info, actions: vec![], raster: Raster::default(), program, size: (0, 0), step: Duration::from_secs_f64(1000.0 / f64::from(hz)), last: now, next: None, late: None, pointer: None, under: None, asked: false, full: true, shown: false });
        self.frame(el)
    }
    fn frame(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let Some(o) = &mut self.open else { return Ok(()) };
        let size = o.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(()) };
        o.last = Instant::now();
        egui_winit::update_viewport_info(&mut o.info, &self.ctx, &o.window, false);
        let mut raw = o.input.take_egui_input(&o.window);
        raw.viewports.insert(ViewportId::ROOT, o.info.clone());
        let closing = o.info.close_requested();
        o.info.events.clear();
        o.late = None;
        o.under = before_frame(&self.ctx, o.pointer);
        let mut out = self.ctx.run_ui(raw, |ui| o.program.update(ui));
        o.input.handle_platform_output_with_event_loop(&o.window, el, out.platform_output);
        let cmds = out.viewport_output.remove(&ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
        let stay = cmds.iter().any(|c| matches!(c, ViewportCommand::CancelClose));
        egui_winit::process_viewport_commands(&self.ctx, &mut o.info, cmds, &o.window, &mut o.actions);
        if o.info.close_requested() {
            self.ctx.request_repaint();
        }
        o.raster.update(&out.textures_delta);
        let list = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        if o.size != (size.width, size.height) {
            o.surface.resize(w, h).map_err(|e| e.to_string())?;
            o.size = (size.width, size.height);
            o.full = true;
        }
        let mut b = o.surface.buffer_mut().map_err(|e| e.to_string())?;
        let full = o.full || b.age() != 1;
        let back = self.ctx.global_style().visuals.panel_fill;
        let d = o.raster.paint(&mut b, size.width as usize, size.height as usize, out.pixels_per_point, &list, back, full);
        if full {
            b.present().map_err(|e| e.to_string())?;
        } else if let Some(r) = d.into_iter().reduce(|a, b| {
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
        }) {
            let r: Vec<softbuffer::Rect> = NonZeroU32::new(r[2]).zip(NonZeroU32::new(r[3])).map(|(w, h)| softbuffer::Rect { x: r[0], y: r[1], width: w, height: h }).into_iter().collect();
            b.present_with_damage(&r).map_err(|e| e.to_string())?;
        }
        o.full = false;
        o.raster.free(&out.textures_delta);
        out.textures_delta.clear();
        if !o.shown {
            o.shown = true;
            o.full = true;
            o.window.set_visible(true);
            o.asked = true;
            o.window.request_redraw();
        }
        if closing && !stay {
            o.program.exit();
            el.exit();
        }
        Ok(())
    }
    fn at(&mut self, t: Instant, key: bool) {
        if let Some(o) = &mut self.open {
            let t = if key { t } else { t.max(o.last + o.step) };
            o.next = Some(o.next.map_or(t, |n| n.min(t)));
        }
    }
    fn fail(&mut self, el: &ActiveEventLoop, r: Result<(), String>) {
        if let Err(e) = r {
            self.error = Some(e);
            el.exit();
        }
    }
}

impl ApplicationHandler<Event> for Shell {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.open.is_none() {
            let r = self.create(el);
            self.fail(el, r);
        }
    }
    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {}
    fn user_event(&mut self, _: &ActiveEventLoop, e: Event) {
        match e {
            Event::Repaint(t) => self.at(t, false),
            Event::Access(e) => {
                if let Some(o) = &mut self.open {
                    match e.window_event {
                        accesskit_winit::WindowEvent::InitialTreeRequested => {
                            self.ctx.enable_accesskit();
                            self.ctx.request_repaint();
                        }
                        accesskit_winit::WindowEvent::ActionRequested(r) => {
                            o.input.on_accesskit_action_request(r);
                            self.ctx.request_repaint();
                        }
                        accesskit_winit::WindowEvent::AccessibilityDeactivated => self.ctx.disable_accesskit(),
                    }
                }
            }
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let Some(o) = &mut self.open else { return };
        match &e {
            WindowEvent::RedrawRequested => {
                o.full |= !std::mem::take(&mut o.asked);
                let r = self.frame(el);
                return self.fail(el, r);
            }
            WindowEvent::CloseRequested => {
                o.info.events.push(ViewportEvent::Close);
                self.ctx.request_repaint();
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                o.full = true;
                o.window.request_redraw();
            }
            _ => {}
        }
        if matches!(&e, WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed()) || matches!(e, WindowEvent::MouseWheel { .. } | WindowEvent::MouseInput { .. }) {
            announce(&o.window);
        }
        if matches!(e, WindowEvent::CursorEntered { .. }) {
            return;
        }
        let repaint = o.input.on_window_event(&o.window, &e).repaint;
        match e {
            WindowEvent::CursorMoved { position: p, .. } => {
                let k = egui_winit::pixels_per_point(&self.ctx, &o.window);
                let p = egui::pos2(p.x as f32 / k, p.y as f32 / k);
                o.pointer = Some(p);
                if still(&self.ctx, &o.under, p) {
                    let v = &mut o.input.egui_input_mut().events;
                    if let [.., egui::Event::PointerMoved(_), egui::Event::PointerMoved(_)] = v[..] {
                        v.remove(v.len() - 2);
                    }
                    o.late = Some(Instant::now() + PAUSE);
                    return;
                }
            }
            WindowEvent::CursorLeft { .. } => o.pointer = None,
            _ => {}
        }
        if repaint {
            self.at(Instant::now(), matches!(e, WindowEvent::KeyboardInput { .. }));
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(o) = &mut self.open else { return };
        match o.next.into_iter().chain(o.late).min() {
            Some(t) if t <= Instant::now() => {
                o.next = None;
                o.late = None;
                o.asked = true;
                o.window.request_redraw();
                el.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}
