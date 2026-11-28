//! Integración con el escritorio: ventana principal, bandeja del sistema y atajo global.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::clipboard::Clipboard;
use crate::error::{AppError, Result};
use crate::prefs::PrefsState;
use crate::store::Store;
use crate::vaultdb::Session;

/// Traza de diagnóstico de la ventana (solo en desarrollo; nunca lleva datos de vaults).
pub fn trace(app: &AppHandle, what: &str) {
    #[cfg(debug_assertions)]
    {
        let (vis, foc, min) = app
            .get_webview_window("main")
            .map(|w| (w.is_visible().unwrap_or(false), w.is_focused().unwrap_or(false), w.is_minimized().unwrap_or(false)))
            .unwrap_or_default();
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() % 86400).unwrap_or(0);
        eprintln!(
            "[kpm {:02}:{:02}:{:02} UTC] {what} visible={vis} focused={foc} minimized={min}",
            t / 3600,
            t / 60 % 60,
            t % 60
        );
    }
    #[cfg(not(debug_assertions))]
    let _ = (app, what);
}

/// Trae la ventana al frente (aunque esté minimizada u oculta en la bandeja) y pide enfocar el buscador.
pub fn show_main(app: &AppHandle) {
    trace(app, "show_main");
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        repaint(&w); // por si el WebView se quedó sin pintar mientras estaba oculto o detrás de otras ventanas
        let _ = w.set_focus();
        let _ = app.emit("focus-search", ());
    }
}

/// Oculta la ventana en la bandeja del sistema.
pub fn hide_main(app: &AppHandle) {
    trace(app, "hide_main");
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// Bloquea todo lo sensible: la configuración cifrada, el vault abierto y el portapapeles.
/// No avisa a la interfaz: la usa el comando `lock`, que ya viene de ella.
pub fn lock_state(app: &AppHandle) {
    trace(app, "lock_state");
    app.state::<Store>().lock();
    close_vault(app);
    app.state::<Clipboard>().clear_if_ours();
}

/// Como `lock_state`, pero pide además a la interfaz que pase a la pantalla de bloqueo
/// (bandeja, ocultar la ventana). Si la interfaz llamara a esto, su propio evento la haría bloquear otra vez
/// en bucle y deshacería cualquier desbloqueo.
pub fn lock_all(app: &AppHandle) {
    lock_state(app);
    let _ = app.emit("lock-request", ());
}

/// Cierra el vault que se está navegando. La exclusión de capturas no se toca aquí (ver `protect_window`).
pub fn close_vault(app: &AppHandle) {
    app.state::<Session>().close();
}

/// Si la ventana está ahora mismo excluida de capturas. Cada bloqueo pide «desproteger»; sin este estado
/// se llamaba a Windows (`SetWindowDisplayAffinity`) en cada bloqueo aunque no hubiera nada que cambiar, y eso
/// dejaba la ventana en blanco tras el bloqueo automático por inactividad.
#[derive(Default)]
pub struct CaptureProtection(std::sync::atomic::AtomicBool);

/// Excluye la ventana de capturas de pantalla y de compartir pantalla. Solo toca Windows si el estado cambia.
pub fn protect_window(app: &AppHandle, on: bool) {
    use std::sync::atomic::Ordering;
    if app.state::<CaptureProtection>().0.swap(on, Ordering::SeqCst) == on {
        return;
    }
    trace(app, if on { "protect ON" } else { "protect OFF" });
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_content_protected(on);
        repaint(&w);
    }
}

/// Fuerza un repintado completo de la ventana (cambiar la afinidad de captura puede dejarla sin pintar).
fn repaint(w: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
        };
        if let Ok(hwnd) = w.hwnd() {
            unsafe {
                let _ = SetWindowPos(
                    HWND(hwnd.0 as _),
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
    #[cfg(not(windows))]
    let _ = w;
}

/// Textos del menú de la bandeja: (abrir, bloquear, cerrar). Cualquier idioma desconocido usa inglés.
pub fn tray_labels(language: &str) -> (&'static str, &'static str, &'static str) {
    match language {
        "es" => ("Abrir KP Manager", "Bloquear", "Cerrar KP Manager"),
        _ => ("Open KP Manager", "Lock", "Quit KP Manager"),
    }
}

/// Elementos del menú, guardados para poder cambiar su idioma sin reconstruir la bandeja.
struct TrayItems {
    open: MenuItem<tauri::Wry>,
    lock: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

pub fn set_tray_language(app: &AppHandle, language: &str) {
    if let Some(items) = app.try_state::<TrayItems>() {
        let (open, lock, quit) = tray_labels(language);
        let _ = items.open.set_text(open);
        let _ = items.lock.set_text(lock);
        let _ = items.quit.set_text(quit);
    }
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let (l_open, l_lock, l_quit) = tray_labels("es");
    let open = MenuItem::with_id(app, "open", l_open, true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", l_lock, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", l_quit, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &lock, &quit])?;
    // La interfaz fija el idioma real nada más arrancar (`set_tray_language`).
    app.manage(TrayItems { open, lock, quit });

    let mut tray = TrayIconBuilder::new()
        .tooltip("KP Manager")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| match ev.id.as_ref() {
            "open" => show_main(app),
            "lock" => lock_all(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    // Icono propio de la bandeja: solo la calavera, que a 16–24 px se reconoce (el de la app lleva texto).
    tray = tray.icon(tauri::include_image!("icons/tray.png"));
    tray.build(app)?;
    Ok(())
}

/// Minimizar a la bandeja: se oculta la ventana cuando pasa a minimizada, sea cual sea la vía
/// (botón propio, barra de tareas, Win+↓).
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    match event {
        WindowEvent::Focused(f) => trace(window.app_handle(), if *f { "event focused" } else { "event unfocused" }),
        WindowEvent::Resized(_) => trace(window.app_handle(), "event resized"),
        _ => {}
    }
    let prefs = window.app_handle().state::<PrefsState>().get();
    // Oculta la ventana y, si está configurado, bloquea antes de que quede fuera de la vista.
    let hide = |window: &tauri::Window| {
        if prefs.lock_on_hide {
            lock_all(window.app_handle());
        }
        let _ = window.hide();
    };
    match event {
        WindowEvent::Resized(_) => {
            if prefs.minimize_to_tray && window.is_minimized().unwrap_or(false) {
                hide(window);
            }
        }
        // Cerrar no termina la app: sigue en la bandeja y accesible con el atajo global.
        // Salir de verdad es «Cerrar» en el menú de la bandeja (`app.exit`, que no pasa por aquí).
        WindowEvent::CloseRequested { api, .. } => {
            if prefs.close_to_tray {
                api.prevent_close();
                hide(window);
            }
        }
        _ => {}
    }
}

/// Resultado del último intento de registrar el atajo global: `None` = registrado (o sin atajo).
/// Se guarda como JSON (`{code, arg, message}`) para que la interfaz lo muestre traducido.
#[derive(Default)]
pub struct ShortcutStatus(pub std::sync::Mutex<Option<serde_json::Value>>);

impl ShortcutStatus {
    pub fn set(&self, result: &Result<()>) {
        *self.0.lock().unwrap() = result.as_ref().err().and_then(|e| serde_json::to_value(e).ok());
    }

    pub fn get(&self) -> Option<serde_json::Value> {
        self.0.lock().unwrap().clone()
    }
}

fn parse(s: &str) -> Result<Shortcut> {
    s.parse::<Shortcut>()
        .map_err(|_| AppError::msg_arg("shortcutInvalid", s))
}

/// Registra `new` y libera `old`. Si `new` no se puede registrar (p. ej. lo usa otra app), se conserva `old`.
pub fn change_shortcut(app: &AppHandle, old: Option<&str>, new: Option<&str>) -> Result<()> {
    let gs = app.global_shortcut();
    let new_sc = new.map(parse).transpose()?;
    let old_sc = old.and_then(|o| parse(o).ok());
    if let Some(o) = old_sc {
        let _ = gs.unregister(o);
    }
    if let Some(n) = new_sc {
        if let Err(e) = gs.register(n) {
            if let Some(o) = old_sc {
                let _ = gs.register(o);
            }
            return Err(AppError::msg_arg("shortcutRegister", e.to_string()));
        }
    }
    Ok(())
}
