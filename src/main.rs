#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod ffmpeg;
mod media_info;
mod media_server;
mod process_runner;
mod rpc;
mod single_instance;
mod state;
mod tools_installer;
mod updater;
mod win;
mod ytdlp_runner;

use media_server::start_media_server;
use rpc::{Api, UserEvent};
use serde_json::Value;
use state::AppState;
use std::sync::{mpsc, Arc, Mutex};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::WebViewBuilder;

const DEV_SERVER_ADDR: &str = "127.0.0.1:5173";
const DEV_SERVER_URL: &str = "http://localhost:5173";
const IPC_WORKER_COUNT: usize = 4;

const BRIDGE_JS: &str = r#"
window.__rpcNextId = 1;
window.__rpcCallbacks = {};
window.__resolveRpc = function(id, res) {
  if (window.__rpcCallbacks[id]) {
    window.__rpcCallbacks[id].resolve(res);
    delete window.__rpcCallbacks[id];
  }
};
window.__rejectRpc = function(id, err) {
  if (window.__rpcCallbacks[id]) {
    window.__rpcCallbacks[id].reject(err);
    delete window.__rpcCallbacks[id];
  }
};
window.__clipforge = {
  api: new Proxy({}, {
    get: function(target, prop) {
      return function() {
        var args = Array.prototype.slice.call(arguments);
        return new Promise(function(resolve, reject) {
          var id = String(window.__rpcNextId++);
          window.__rpcCallbacks[id] = { resolve: resolve, reject: reject };
          window.ipc.postMessage(JSON.stringify({ id: id, method: prop, args: args }));
        });
      };
    }
  })
};
window.dispatchEvent(new Event('clipforgeready'));
"#;

fn load_app_icon() -> Option<tao::window::Icon> {
    const ICON_RGBA: &[u8] = include_bytes!("app_icon.rgba");
    tao::window::Icon::from_rgba(ICON_RGBA.to_vec(), 32, 32).ok()
}

fn load_tray_icon() -> Option<tray_icon::Icon> {
    const ICON_RGBA: &[u8] = include_bytes!("app_icon.rgba");
    match tray_icon::Icon::from_rgba(ICON_RGBA.to_vec(), 32, 32) {
        Ok(icon) => Some(icon),
        Err(e) => {
            eprintln!("Failed to load tray icon: {}", e);
            None
        }
    }
}

struct IpcRequest {
    id: String,
    method: String,
    args: Value,
}

fn spawn_ipc_pool(
    api: Arc<Api>,
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
) -> mpsc::SyncSender<IpcRequest> {
    let (tx, rx) = mpsc::sync_channel::<IpcRequest>(64);
    let rx = Arc::new(Mutex::new(rx));

    for _ in 0..IPC_WORKER_COUNT {
        let rx_clone = rx.clone();
        let api_ref = api.clone();
        let proxy_ref = proxy.clone();
        std::thread::spawn(move || loop {
            let job = {
                let Ok(guard) = rx_clone.lock() else { break };
                guard.recv()
            };
            let Ok(req) = job else { break };
            let result = api_ref.handle_rpc(&req.method, &req.args);
            let res_str = serde_json::to_string(&result).unwrap_or_else(|_| "null".to_string());
            let id_escaped = serde_json::to_string(&req.id).unwrap_or_else(|_| "\"\"".to_string());
            let js = format!("window.__resolveRpc({}, {});", id_escaped, res_str);
            let _ = proxy_ref.send_event(UserEvent::EvalJs(js));
        });
    }

    tx
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 0. Single instance check: prevent multiple concurrent instances
    let _single_instance_guard = match single_instance::check_single_instance() {
        Some(guard) => guard,
        None => return Ok(()),
    };

    // 1. Initialize shared app state and start embedded local media server
    let app_state = AppState::new();
    let media_server_url = start_media_server(app_state.clone());
    println!("Native Rust Media Server listening at {}", media_server_url);

    // 2. Initialize Tao Event Loop with UserEvent support
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let proxy_tray = proxy.clone();
    tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
        let _ = proxy_tray.send_event(UserEvent::TrayIconEvent(event));
    }));

    let proxy_menu = proxy.clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = proxy_menu.send_event(UserEvent::MenuEvent(event));
    })));

    let tray_menu = tray_icon::menu::Menu::new();
    let show_item = tray_icon::menu::MenuItem::new("Открыть ClipForge", true, None);
    let quit_item = tray_icon::menu::MenuItem::new("Выход", true, None);
    let show_id = show_item.id().clone();
    let quit_id = quit_item.id().clone();
    let _ = tray_menu.append_items(&[&show_item, &quit_item]);

    let mut tray_builder = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("ClipForge")
        .with_menu_on_left_click(false);

    if let Some(tray_icon_img) = load_tray_icon() {
        tray_builder = tray_builder.with_icon(tray_icon_img);
    }

    let tray_icon = tray_builder.build()?;

    // 3. Build native desktop window
    let mut window_builder = WindowBuilder::new()
        .with_title("ClipForge")
        .with_inner_size(LogicalSize::new(1280.0, 850.0))
        .with_min_inner_size(LogicalSize::new(960.0, 640.0));

    if let Some(icon) = load_app_icon() {
        window_builder = window_builder.with_window_icon(Some(icon));
    }

    let window = window_builder.build(&event_loop)?;
    single_instance::register_main_window(&window, proxy.clone());

    // 4. Initialize API controller and bounded IPC worker pool
    let dnd_state = app_state.clone();
    let dnd_proxy = proxy.clone();
    let api = Arc::new(Api::new(app_state, proxy.clone()));
    let ipc_tx = spawn_ipc_pool(api.clone(), proxy.clone());

    let data_dir = if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        std::path::PathBuf::from(local_app_data)
            .join("ClipForge")
            .join("EBWebView")
    } else {
        std::env::temp_dir().join("ClipForge").join("EBWebView")
    };
    let _ = std::fs::create_dir_all(&data_dir);
    let mut web_context = wry::WebContext::new(Some(data_dir));

    // 5. Select target URL: probe for Vite dev server on 127.0.0.1:5173 for live HMR
    let mut target_url = media_server_url;
    if let Ok(addr) = DEV_SERVER_ADDR.parse() {
        if let Ok(stream) =
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(150))
        {
            drop(stream);
            println!(
                "[DevMode] Vite dev server detected at {}! Connecting for live HMR...",
                DEV_SERVER_URL
            );
            target_url = DEV_SERVER_URL.to_string();
        }
    }

    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&target_url)
        .with_devtools(cfg!(debug_assertions))
        .with_initialization_script(BRIDGE_JS)
        .with_drag_drop_handler(move |event| {
            match event {
                wry::DragDropEvent::Enter { .. } => {
                    let _ = dnd_proxy.send_event(UserEvent::EvalJs(
                        "if (window.onDragState) window.onDragState(true);".to_string(),
                    ));
                }
                wry::DragDropEvent::Leave => {
                    let _ = dnd_proxy.send_event(UserEvent::EvalJs(
                        "if (window.onDragState) window.onDragState(false);".to_string(),
                    ));
                }
                wry::DragDropEvent::Drop { paths, .. } => {
                    let _ = dnd_proxy.send_event(UserEvent::EvalJs(
                        "if (window.onDragState) window.onDragState(false);".to_string(),
                    ));
                    let mut list = Vec::new();
                    for p in paths {
                        if p.is_file() {
                            dnd_state.allow_path(&p);
                            list.push(p.to_string_lossy().to_string());
                        }
                    }
                    if !list.is_empty() {
                        if let Ok(payload) = serde_json::to_string(&list) {
                            let js = format!(
                                "if (window.onFilesDropped) window.onFilesDropped({});",
                                payload
                            );
                            let _ = dnd_proxy.send_event(UserEvent::EvalJs(js));
                        }
                    }
                }
                _ => {}
            }
            false
        })
        .with_ipc_handler(move |req| {
            if let Ok(val) = serde_json::from_str::<Value>(req.body()) {
                let job = IpcRequest {
                    id: val["id"].as_str().unwrap_or("").to_string(),
                    method: val["method"].as_str().unwrap_or("").to_string(),
                    args: val["args"].clone(),
                };
                let _ = ipc_tx.try_send(job);
            }
        })
        .build(&window)?;

    let api_exit = api;

    // 6. Run native Tao event loop
    event_loop.run(move |event, _, control_flow| {
        let _keep_tray_alive = &tray_icon;
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(UserEvent::RestoreWindow) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::EvalJs(script)) => {
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::TrayIconEvent(
                tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                }
                | tray_icon::TrayIconEvent::DoubleClick {
                    button: tray_icon::MouseButton::Left,
                    ..
                },
            )) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::MenuEvent(menu_event)) => {
                if menu_event.id == show_id {
                    window.set_visible(true);
                    window.set_minimized(false);
                    window.set_focus();
                } else if menu_event.id == quit_id {
                    api_exit.cancel();
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                window.set_visible(false);
            }
            _ => (),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_tray_icon_rgba() {
        assert!(load_tray_icon().is_some());
    }
}
