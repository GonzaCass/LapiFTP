#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod erase;
mod filezilla;
mod ftp;
#[path = "../assets/icon.rs"]
mod icon;
mod ipc;
mod listing;
mod local;
mod model;
mod names;
mod net;
mod remote;
mod secret;
mod sftp;
mod store;
mod update;

use serde_json::{json, Value};
use std::sync::Arc;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    window::{ResizeDirection, WindowBuilder},
};
use wry::{http, DragDropEvent, WebContext, WebViewBuilder};

const INDEX_HTML: &str = include_str!("../assets/ui/index.html");
const APP_JS: &str = include_str!("../assets/ui/app.js");
const APP_CSS: &str = include_str!("../assets/ui/app.css");
const ORIGIN: &str = "http://lapiftp.localhost/";

enum Ui { Window(String), Script(String), Close }

/// Deja un JSON listo para incrustarlo en un script.
fn js(v: &Value) -> String { v.to_string().replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029") }

fn main() -> wry::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("runtime");
    let _guard = runtime.enter();
    let event_loop = EventLoopBuilder::<Ui>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let events = proxy.clone();
    let app = app::App::new(store::Store::load(store::Store::dir()), Arc::new(move |name, data| {
        let _ = events.send_event(Ui::Script(format!("window.__lapiEvent&&window.__lapiEvent({},{})", json!(name), js(&data))));
    }));
    app.start();
    update::clean();

    let (rgba, w, h) = icon::rgba(3);
    let window = WindowBuilder::new()
        .with_title("LapiFTP")
        .with_inner_size(LogicalSize::new(1320.0, 840.0))
        .with_min_inner_size(LogicalSize::new(960.0, 600.0))
        .with_window_icon(tao::window::Icon::from_rgba(rgba, w, h).ok())
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .build(&event_loop)
        .expect("No se pudo crear la ventana");
    let round: i32 = 2;
    unsafe { windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(window.hwnd() as _, 33, &round as *const i32 as _, 4) };

    // Los datos del navegador van a la carpeta de la app, no al lado del .exe.
    let mut context = WebContext::new(Some(store::Store::dir().join("webview")));
    let (ipc_proxy, drop_proxy, ipc_app, handle) = (proxy.clone(), proxy.clone(), app.clone(), runtime.handle().clone());
    let webview = WebViewBuilder::with_web_context(&mut context)
        .with_background_color((9, 9, 11, 255))
        .with_custom_protocol("lapiftp".into(), |_, request| {
            let (mime, body) = match request.uri().path() {
                "/app.css" => ("text/css; charset=utf-8", APP_CSS),
                "/app.js" => ("application/javascript; charset=utf-8", APP_JS),
                _ => ("text/html; charset=utf-8", INDEX_HTML),
            };
            http::Response::builder()
                .header(http::header::CONTENT_TYPE, mime)
                .header("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:")
                .body(body.as_bytes().to_vec().into())
                .unwrap()
        })
        .with_navigation_handler(|url| url.starts_with(ORIGIN))
        .with_drag_drop_handler(move |e| {
            let (kind, paths, pos) = match e {
                DragDropEvent::Enter { paths, position } => ("enter", paths, position),
                DragDropEvent::Over { position } => ("over", vec![], position),
                DragDropEvent::Drop { paths, position } => ("drop", paths, position),
                _ => ("leave", vec![], (0, 0)),
            };
            let _ = drop_proxy.send_event(Ui::Script(format!("window.__lapiEvent&&window.__lapiEvent('files',{})", js(&json!({ "kind": kind, "paths": paths, "x": pos.0, "y": pos.1 })))));
            true
        })
        .with_ipc_handler(move |req| {
            let raw = req.body();
            if let Some(cmd) = raw.strip_prefix("win:") { let _ = ipc_proxy.send_event(Ui::Window(cmd.into())); return; }
            let Ok(mut msg) = serde_json::from_str::<Value>(raw) else { return };
            let (proxy, app) = (ipc_proxy.clone(), ipc_app.clone());
            handle.spawn(async move {
                let cmd = msg["cmd"].as_str().unwrap_or_default().to_string();
                let reply = match ipc::handle(app, &cmd, msg["args"].take()).await {
                    Ok(data) => json!({ "id": msg["id"], "ok": true, "data": data }),
                    Err(e) => json!({ "id": msg["id"], "ok": false, "error": e.json() }),
                };
                let _ = proxy.send_event(Ui::Script(format!("window.__lapiReply({})", js(&reply))));
            });
        })
        .with_url(ORIGIN)
        .build(&window)?;

    let _ = runtime.block_on(async { tokio::fs::remove_dir_all(std::env::temp_dir().join("LapiFTP")).await });
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if app.busy() > 0 { let _ = webview.evaluate_script("window.__lapiEvent&&window.__lapiEvent('closing',null)"); } else { app.save_queue(); *flow = ControlFlow::Exit; }
            }
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                let _ = webview.evaluate_script(&format!("window.__lapiEvent&&window.__lapiEvent('window',{})", window.is_maximized()));
            }
            Event::UserEvent(Ui::Script(s)) => { let _ = webview.evaluate_script(&s); }
            Event::UserEvent(Ui::Close) => { app.save_queue(); *flow = ControlFlow::Exit; }
            Event::UserEvent(Ui::Window(cmd)) => {
                let edge = |d| { let _ = window.drag_resize_window(d); };
                match cmd.as_str() {
                    "drag" => { let _ = window.drag_window(); }
                    "min" => window.set_minimized(true),
                    "max" => window.set_maximized(!window.is_maximized()),
                    "close" => if app.busy() > 0 { let _ = webview.evaluate_script("window.__lapiEvent&&window.__lapiEvent('closing',null)"); } else { let _ = proxy.send_event(Ui::Close); },
                    "quit" => { let _ = proxy.send_event(Ui::Close); }
                    "n" => edge(ResizeDirection::North), "s" => edge(ResizeDirection::South), "e" => edge(ResizeDirection::East), "w" => edge(ResizeDirection::West),
                    "ne" => edge(ResizeDirection::NorthEast), "nw" => edge(ResizeDirection::NorthWest), "se" => edge(ResizeDirection::SouthEast), "sw" => edge(ResizeDirection::SouthWest),
                    _ => {}
                }
            }
            _ => {}
        }
    });
}
