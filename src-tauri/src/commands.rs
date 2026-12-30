use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};
use zeroize::Zeroizing;

use crate::backup;
use crate::crypto::Keys;
use crate::edit::{self, EditStatus, EntryInput};
use crate::error::{AppError, Result};
use crate::export;
use crate::hello::{self, Hello};
use crate::keepass;
use crate::qr;
use crate::prefs::{LANGUAGES, Prefs, PrefsState, THEMES};
use crate::shell;
use crate::model::{Executable, Vault};
use crate::scan::{self, Candidate, is_under, path_key};
use crate::store::Store;
use crate::vaultdb::{self, EntryDetail, EntryForm, Session, TotpView, TreeView, VersionView};
use crate::{attach, clipboard::Clipboard};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultView {
    id: String,
    client: String,
    path: String,
    keyfile: Option<String>,
    has_password: bool,
    favorite: bool,
    last_opened: Option<u64>,
    tags: Vec<String>,
    open_external: bool,
}

impl From<&Vault> for VaultView {
    fn from(v: &Vault) -> Self {
        Self {
            id: v.id.clone(),
            client: v.client.clone(),
            path: v.path.to_string_lossy().into_owned(),
            keyfile: v.keyfile.as_ref().map(|k| k.to_string_lossy().into_owned()),
            has_password: v.password.as_ref().is_some_and(|p| !p.is_empty()),
            favorite: v.favorite,
            last_opened: v.last_opened,
            tags: v.tags.clone(),
            open_external: v.open_external,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultInput {
    client: String,
    path: String,
    keyfile: Option<String>,
    /// `None` o vacío = no cambiar la contraseña guardada.
    password: Option<String>,
    #[serde(default)]
    clear_password: bool,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    open_external: bool,
}

impl VaultInput {
    fn validate(&self) -> Result<()> {
        if self.client.trim().is_empty() || self.path.trim().is_empty() {
            return Err(AppError::msg("clientPathRequired"));
        }
        Ok(())
    }

    fn apply(self, v: &mut Vault) {
        v.client = self.client.trim().to_owned();
        v.path = PathBuf::from(self.path.trim());
        v.keyfile = self.keyfile.filter(|k| !k.trim().is_empty()).map(PathBuf::from);
        v.tags = crate::model::normalize_tags(self.tags);
        v.open_external = self.open_external;
        if self.clear_password {
            v.password = None;
        } else if let Some(p) = self.password.filter(|p| !p.is_empty()) {
            v.password = Some(Zeroizing::new(p));
        }
    }
}

#[derive(Deserialize)]
pub struct ImportItem {
    client: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    exists: bool,
    unlocked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    keepassxc_path: Option<String>,
    default_keyfile: Option<String>,
    template: Option<String>,
}

#[tauri::command]
pub fn status(store: State<Store>) -> Status {
    Status { exists: store.exists(), unlocked: store.is_unlocked() }
}

#[tauri::command]
pub fn unlock(store: State<Store>, password: String) -> Result<()> {
    let password = Zeroizing::new(password);
    store.unlock(&password)
}

#[tauri::command]
pub fn lock(app: tauri::AppHandle) {
    shell::lock_state(&app);
}

/// Bloqueo por inactividad: primero pasa la ventana a la bandeja y después bloquea. En ese orden, el cambio de
/// protección de capturas al cerrar el vault ocurre con la ventana oculta, no detrás de otras ventanas, donde
/// la dejaba en blanco. No depende de temporizadores de la interfaz, que el WebView frena en segundo plano.
#[tauri::command]
pub fn lock_idle(app: tauri::AppHandle) {
    shell::trace(&app, "lock_idle");
    shell::hide_main(&app);
    shell::lock_state(&app);
}

#[tauri::command]
pub fn change_master_password(store: State<Store>, hello: State<Hello>, password: String) -> Result<()> {
    let password = Zeroizing::new(password);
    store.change_password(&password)?;
    // La contraseña guardada para Hello ya no sirve; hay que volver a activarlo.
    hello.disable();
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloStatus {
    supported: bool,
    enabled: bool,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Invalid(e.to_string()))?
}

#[tauri::command]
pub async fn hello_status(hello: State<'_, Hello>) -> Result<HelloStatus> {
    let enabled = hello.enabled();
    let supported = blocking(|| Ok(hello::supported())).await?;
    Ok(HelloStatus { supported, enabled })
}

/// Pide la contraseña maestra (se verifica) y la protege con Windows Hello.
#[tauri::command]
pub async fn hello_enable(store: State<'_, Store>, hello: State<'_, Hello>, password: String) -> Result<()> {
    let password = Zeroizing::new(password);
    store.verify(&password)?;
    let hello = hello.inner().clone();
    blocking(move || hello.enable(&password)).await
}

#[tauri::command]
pub fn hello_disable(hello: State<Hello>) {
    hello.disable();
}

/// Borra todos los datos cifrados (clientes, credenciales, carpetas, contraseña maestra y Windows Hello).
/// Conserva las preferencias de aspecto y no toca ningún `.kdbx`.
#[tauri::command]
pub fn reset_data(store: State<Store>, hello: State<Hello>) -> Result<()> {
    store.erase()?;
    hello.disable();
    Ok(())
}

// ───────────────────────── Ubicación del fichero de datos ─────────────────────────

const DATA_FILE_NAME: &str = "vaults.enc";

/// Dónde guarda el fichero de datos si el usuario no elige otro sitio.
pub struct DefaultDataFile(pub PathBuf);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataLocation {
    path: String,
    is_default: bool,
    exists: bool,
}

fn data_location_view(store: &Store, default: &DefaultDataFile) -> DataLocation {
    let path = store.path();
    DataLocation { path: path.to_string_lossy().into_owned(), is_default: path == default.0, exists: path.is_file() }
}

#[tauri::command]
pub fn data_location(store: State<Store>, default: State<DefaultDataFile>) -> DataLocation {
    data_location_view(&store, &default)
}

/// Cambia dónde se guarda el fichero de datos. Los cuadros de selección los abre Rust: la interfaz nunca decide
/// una ruta. `action`:
/// - `folder`: elegir una carpeta (el fichero será `vaults.enc` dentro de ella);
/// - `existing`: usar un fichero de datos que ya existe (de otro equipo, de una copia…);
/// - `default`: volver a la carpeta de configuración de la app.
///
/// Con `move_data` y la app desbloqueada, el fichero actual se copia al destino (sin pisar nada), se comprueba
/// y se borra el antiguo. Sin ello se pasa a usar el fichero del destino, que se desbloqueará con su propia
/// contraseña maestra, y la app se bloquea. Devuelve `None` si el usuario cancela el cuadro.
#[tauri::command]
pub async fn change_data_location(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    prefs: State<'_, PrefsState>,
    hello: State<'_, Hello>,
    default: State<'_, DefaultDataFile>,
    action: String,
    move_data: bool,
) -> Result<Option<DataLocation>> {
    use tauri_plugin_dialog::DialogExt;

    let default_path = default.0.clone();
    let picker = app.clone();
    let target: PathBuf = match action.as_str() {
        "default" => default_path.clone(),
        "folder" => {
            let dir = blocking(move || Ok(picker.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()))).await?;
            match dir {
                Some(dir) => dir.join(DATA_FILE_NAME),
                None => return Ok(None),
            }
        }
        "existing" => {
            let file = blocking(move || {
                Ok(picker.dialog().file().add_filter("KP Manager", &["enc"]).blocking_pick_file().and_then(|p| p.into_path().ok()))
            })
            .await?;
            match file {
                Some(file) => file,
                None => return Ok(None),
            }
        }
        _ => return Err(AppError::NotFound),
    };

    // Un fichero que ya está en el destino debe ser de KP Manager; si lo elegido es «uno existente», debe estar.
    let present = target.is_file();
    if present && !Keys::looks_valid(&std::fs::read(&target)?) {
        return Err(AppError::msg("dataNotKpm"));
    }
    if action == "existing" && !present {
        return Err(AppError::msg("dataNotKpm"));
    }
    if target == store.path() {
        return Ok(Some(data_location_view(&store, &default)));
    }
    let stored = (target != default_path).then(|| target.to_string_lossy().into_owned());

    if move_data && action != "existing" && store.is_unlocked() {
        let old = store.relocate(target.clone())?;
        if let Err(e) = prefs.update(|p| p.data_file = stored) {
            // No se pudo recordar el cambio: se vuelve al fichero de antes y se retira la copia.
            store.force_path(old);
            let _ = std::fs::remove_file(&target);
            return Err(e);
        }
        // Todo está en su sitio: el fichero antiguo ya no hace falta.
        let _ = std::fs::remove_file(&old);
    } else {
        let before = store.path();
        if store.is_unlocked() {
            shell::lock_all(&app);
        }
        store.set_path(target)?;
        if let Err(e) = prefs.update(|p| p.data_file = stored) {
            store.force_path(before);
            return Err(e);
        }
        // La contraseña maestra que guarda Windows Hello era la del fichero anterior.
        hello.disable();
    }
    Ok(Some(data_location_view(&store, &default)))
}

/// Recoge los cambios que otro equipo haya sincronizado en el fichero de datos (OneDrive, Drive…). Devuelve si
/// hubo alguno. Si el fichero ya no se puede leer con lo que tenemos (otra contraseña maestra, o una versión más
/// nueva de la app), se bloquea y el error llega a la interfaz.
#[tauri::command]
pub fn sync_data(app: tauri::AppHandle, store: State<Store>) -> Result<bool> {
    match store.sync() {
        Err(e @ AppError::Msg { code: "dataKeyChanged" | "dataNewer", .. }) => {
            shell::lock_all(&app);
            Err(e)
        }
        other => other,
    }
}

/// Autentica con Windows Hello y desbloquea. Si falla, la UI cae a la contraseña maestra.
#[tauri::command]
pub async fn hello_unlock(store: State<'_, Store>, hello: State<'_, Hello>) -> Result<()> {
    let h = hello.inner().clone();
    let password = blocking(move || h.unlock()).await?;
    match store.unlock(&password) {
        Err(AppError::WrongPassword) => {
            hello.disable();
            Err(AppError::msg("helloStaleMaster"))
        }
        other => other,
    }
}

#[tauri::command]
pub fn list_vaults(store: State<Store>) -> Result<Vec<VaultView>> {
    store.read(|d| d.vaults.iter().map(VaultView::from).collect())
}

#[tauri::command]
pub fn add_vault(store: State<Store>, input: VaultInput) -> Result<VaultView> {
    input.validate()?;
    store.write(|d| {
        let mut v = Vault { id: uuid::Uuid::new_v4().to_string(), ..Default::default() };
        input.apply(&mut v);
        let view = VaultView::from(&v);
        d.vaults.push(v);
        Ok(view)
    })
}

#[tauri::command]
pub fn update_vault(store: State<Store>, id: String, input: VaultInput) -> Result<VaultView> {
    input.validate()?;
    store.write(|d| {
        let v = d.vaults.iter_mut().find(|v| v.id == id).ok_or(AppError::NotFound)?;
        input.apply(v);
        Ok(VaultView::from(&*v))
    })
}

#[tauri::command]
pub fn delete_vault(store: State<Store>, id: String) -> Result<()> {
    store.write(|d| {
        let before = d.vaults.len();
        d.vaults.retain(|v| v.id != id);
        if d.vaults.len() == before { Err(AppError::NotFound) } else { Ok(()) }
    })
}

#[tauri::command]
pub async fn scan_folder(store: State<'_, Store>, path: String) -> Result<Vec<Candidate>> {
    let (existing, ignored): (HashSet<String>, HashSet<String>) = store.read(|d| {
        (
            d.vaults.iter().map(|v| path_key(&v.path)).collect(),
            d.ignored.iter().map(|p| path_key(p)).collect(),
        )
    })?;
    let root = PathBuf::from(path);
    if !root.is_dir() {
        return Err(AppError::msg("folderMissing"));
    }
    // Escaneo completo: devuelve también los descartados, marcados para que la UI los distinga.
    let mut found = scan::scan_dir(&root, &existing);
    for c in &mut found {
        c.ignored = !c.already && ignored.contains(&path_key(&c.path));
    }
    Ok(found)
}

/// Da de alta los candidatos seleccionados (ignora los ya registrados). Devuelve cuántos se añadieron.
#[tauri::command]
pub fn import_candidates(store: State<Store>, items: Vec<ImportItem>) -> Result<usize> {
    store.write(|d| {
        let mut known: HashSet<String> = d.vaults.iter().map(|v| path_key(&v.path)).collect();
        let mut added = 0;
        for it in items {
            let path = PathBuf::from(&it.path);
            if it.client.trim().is_empty() || !known.insert(path_key(&path)) {
                continue;
            }
            d.vaults.push(Vault {
                id: uuid::Uuid::new_v4().to_string(),
                client: it.client.trim().to_owned(),
                path,
                ..Default::default()
            });
            added += 1;
        }
        Ok(added)
    })
}

#[tauri::command]
pub fn open_vault(store: State<Store>, id: String) -> Result<()> {
    let (vault, configured) = store.read(|d| {
        (d.vaults.iter().find(|v| v.id == id).cloned(), d.settings.keepassxc.clone())
    })?;
    let vault = vault.ok_or(AppError::NotFound)?;
    let exe = configured.or_else(keepass::detect).ok_or(AppError::KeePassNotFound)?;
    keepass::open(&exe, &vault)?;
    // Registrar el último uso no debe hacer fallar una apertura que ya ha tenido éxito.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = store.write(|d| {
        if let Some(v) = d.vaults.iter_mut().find(|v| v.id == id) {
            v.last_opened = Some(now);
        }
        Ok(())
    });
    Ok(())
}

#[tauri::command]
pub fn set_favorite(store: State<Store>, id: String, favorite: bool) -> Result<()> {
    store.write(|d| {
        d.vaults.iter_mut().find(|v| v.id == id).ok_or(AppError::NotFound)?.favorite = favorite;
        Ok(())
    })
}

#[tauri::command]
pub fn get_prefs(prefs: State<PrefsState>) -> Prefs {
    prefs.get()
}

/// Preferencias editables desde Ajustes (el atajo global tiene su propio comando).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefsUpdate {
    minimize_to_tray: bool,
    close_to_tray: bool,
    lock_on_hide: bool,
    sort_by_name: bool,
    theme: String,
    language: String,
    check_updates: bool,
    clipboard_clear_secs: u32,
    vault_idle_minutes: u32,
    hide_from_capture: bool,
    show_vault_icons: bool,
    ssh_client: String,
}

#[tauri::command]
pub fn set_prefs(app: tauri::AppHandle, prefs: State<PrefsState>, update: PrefsUpdate) -> Result<Prefs> {
    // Se aplica con el usuario en Ajustes y la ventana delante; no hace nada si no cambia.
    shell::protect_window(&app, update.hide_from_capture);
    // Un valor desconocido (fichero editado a mano, versión futura) vuelve al predeterminado.
    let theme = if THEMES.contains(&update.theme.as_str()) { update.theme } else { "system".into() };
    let language = if LANGUAGES.contains(&update.language.as_str()) { update.language } else { "auto".into() };
    let ssh_client = if crate::prefs::SSH_CLIENTS.contains(&update.ssh_client.as_str()) { update.ssh_client } else { "console".into() };
    prefs.update(|p| {
        p.ssh_client = ssh_client;
        p.minimize_to_tray = update.minimize_to_tray;
        p.close_to_tray = update.close_to_tray;
        p.lock_on_hide = update.lock_on_hide;
        p.sort_by_name = update.sort_by_name;
        p.theme = theme;
        p.language = language;
        p.check_updates = update.check_updates;
        p.clipboard_clear_secs = update.clipboard_clear_secs.min(600);
        p.vault_idle_minutes = update.vault_idle_minutes.min(240);
        p.hide_from_capture = update.hide_from_capture;
        p.show_vault_icons = update.show_vault_icons;
    })
}

/// Solo se acepta un fichero llamado `putty.exe` que exista.
fn is_putty(path: &std::path::Path) -> bool {
    path.is_file() && path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("putty.exe"))
}

/// Elige `putty.exe` en un cuadro nativo abierto desde Rust: la ruta de un programa que luego se ejecuta
/// nunca la decide la interfaz. `None` si se cancela.
#[tauri::command]
pub async fn pick_putty(app: tauri::AppHandle, prefs: State<'_, PrefsState>) -> Result<Option<Prefs>> {
    use tauri_plugin_dialog::DialogExt;
    let picker = app.clone();
    let file = blocking(move || {
        Ok(picker.dialog().file().add_filter("PuTTY", &["exe"]).blocking_pick_file().and_then(|p| p.into_path().ok()))
    })
    .await?;
    let Some(file) = file else { return Ok(None) };
    if !is_putty(&file) {
        return Err(AppError::msg("puttyInvalid"));
    }
    prefs.update(|p| p.putty_path = Some(file.to_string_lossy().into_owned())).map(Some)
}

#[tauri::command]
pub fn clear_putty(prefs: State<PrefsState>) -> Result<Prefs> {
    prefs.update(|p| p.putty_path = None)
}

/// Recuerda que el usuario ignora esta versión (`None` o vacío = volver a avisar).
#[tauri::command]
pub fn ignore_update(prefs: State<PrefsState>, version: Option<String>) -> Result<Prefs> {
    let version = version.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    prefs.update(|p| p.ignored_update = version)
}

/// Idioma ya resuelto por la interfaz (`es` | `en`) para los textos nativos: menú de la bandeja.
#[tauri::command]
pub fn set_tray_language(app: tauri::AppHandle, language: String) {
    shell::set_tray_language(&app, &language);
}

/// `None` o vacío quita el atajo global. Si no se puede registrar, el anterior se conserva.
#[tauri::command]
pub fn set_shortcut(
    app: tauri::AppHandle,
    prefs: State<PrefsState>,
    status: State<shell::ShortcutStatus>,
    shortcut: Option<String>,
) -> Result<Prefs> {
    let shortcut = shortcut.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let old = prefs.get().shortcut;
    shell::change_shortcut(&app, old.as_deref(), shortcut.as_deref())?;
    status.set(&Ok(())); // el nuevo atajo sí quedó registrado
    prefs.update(|p| p.shortcut = shortcut)
}

/// Motivo por el que el atajo global no está activo, si no lo está (`{code, arg, message}`).
#[tauri::command]
pub fn shortcut_status(status: State<shell::ShortcutStatus>) -> Option<serde_json::Value> {
    status.get()
}

#[tauri::command]
pub fn get_settings(store: State<Store>) -> Result<SettingsView> {
    store.read(|d| SettingsView {
        keepassxc_path: d.settings.keepassxc.as_ref().map(Executable::display),
        default_keyfile: d.settings.default_keyfile.as_ref().map(|p| p.to_string_lossy().into_owned()),
        template: d.settings.template.as_ref().map(|p| p.to_string_lossy().into_owned()),
    })
}

/// `None` o vacío quita la plantilla.
#[tauri::command]
pub fn set_template(store: State<Store>, path: Option<String>) -> Result<SettingsView> {
    let template = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let p = PathBuf::from(p.trim());
            edit::read_template(&p)?;
            Some(p)
        }
        None => None,
    };
    store.write(|d| {
        d.settings.template = template;
        Ok(())
    })?;
    get_settings(store)
}

/// Crea un vault copiando la plantilla y lo da de alta (sin credenciales: se rellenan después en su ficha).
#[tauri::command]
pub fn create_from_template(store: State<Store>, name: String, folder: String) -> Result<VaultView> {
    let template = store.read(|d| d.settings.template.clone())?.ok_or(AppError::msg("templateMissing"))?;
    let path = edit::create_from_template(&template, &PathBuf::from(folder), &name)?;
    let client = name.trim().to_owned();
    store.write(|d| {
        let v = Vault { id: uuid::Uuid::new_v4().to_string(), client, path, ..Default::default() };
        let view = VaultView::from(&v);
        d.vaults.push(v);
        Ok(view)
    })
}

/// `None` o vacío quita la keyfile predeterminada.
#[tauri::command]
pub fn set_default_keyfile(store: State<Store>, path: Option<String>) -> Result<SettingsView> {
    let kf = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let p = PathBuf::from(p.trim());
            if !p.is_file() {
                return Err(AppError::msg("keyfileMissing"));
            }
            Some(p)
        }
        None => None,
    };
    store.write(|d| {
        d.settings.default_keyfile = kf;
        Ok(())
    })?;
    get_settings(store)
}

/// `None` o vacío borra la ruta manual (vuelve a la autodetección).
#[tauri::command]
pub fn set_keepassxc_path(store: State<Store>, path: Option<String>) -> Result<SettingsView> {
    let exe = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let p = PathBuf::from(p.trim());
            if !p.is_file() {
                return Err(AppError::msg("exeMissing"));
            }
            Some(Executable::from_program(p))
        }
        None => None,
    };
    store.write(|d| {
        d.settings.keepassxc = exe;
        Ok(())
    })?;
    get_settings(store)
}

#[tauri::command]
pub fn detect_keepassxc(store: State<Store>) -> Result<SettingsView> {
    let exe = keepass::detect().ok_or(AppError::KeePassNotFound)?;
    store.write(|d| {
        d.settings.keepassxc = Some(exe);
        Ok(())
    })?;
    get_settings(store)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    /// .kdbx en carpetas vigiladas que no están registrados ni ignorados.
    new: Vec<Candidate>,
    /// Vaults registrados cuyo fichero ya no existe (con su unidad accesible).
    missing: Vec<VaultView>,
    /// Vaults que no existen en su ruta pero sí en otra de una carpeta vigilada (carpeta renombrada o movida).
    moved: Vec<Moved>,
    /// Carpetas vigiladas que no se pueden leer (unidad desconectada, red caída…).
    unreachable: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    id: String,
    client: String,
    from: String,
    to: String,
    /// El fichero nuevo se abre con la contraseña y el fichero de clave guardados: es el mismo vault.
    verified: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFolder {
    path: String,
    /// La carpeta se puede leer ahora mismo.
    reachable: bool,
    /// Vaults registrados que están dentro de ella.
    vaults: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedView {
    folders: Vec<WatchedFolder>,
    /// Vaults que el usuario descartó en una revisión y no se vuelven a proponer.
    ignored_count: usize,
}

#[tauri::command]
pub async fn list_watched(store: State<'_, Store>) -> Result<WatchedView> {
    let (watched, vaults, ignored) =
        store.read(|d| (d.watched.clone(), d.vaults.clone(), d.ignored.len()))?;
    let folders = watched
        .iter()
        .map(|w| WatchedFolder {
            path: w.to_string_lossy().into_owned(),
            reachable: w.is_dir(),
            vaults: vaults.iter().filter(|v| is_under(&v.path, w)).count(),
        })
        .collect();
    Ok(WatchedView { folders, ignored_count: ignored })
}

/// Vuelve a proponer los vaults que se habían descartado.
#[tauri::command]
pub fn clear_ignored(store: State<Store>) -> Result<()> {
    store.write(|d| {
        d.ignored.clear();
        Ok(())
    })
}

#[tauri::command]
pub fn add_watched(store: State<Store>, path: String) -> Result<()> {
    let p = PathBuf::from(path);
    if !p.is_dir() {
        return Err(AppError::msg("folderMissing"));
    }
    store.write(|d| {
        if !d.watched.iter().any(|w| path_key(w) == path_key(&p)) {
            d.watched.push(p);
        }
        Ok(())
    })
}

#[tauri::command]
pub fn remove_watched(store: State<Store>, path: String) -> Result<()> {
    let key = path_key(&PathBuf::from(path));
    store.write(|d| {
        d.watched.retain(|w| path_key(w) != key);
        Ok(())
    })
}

/// Revisa las carpetas en seguimiento y los vaults registrados: lo nuevo, lo desaparecido y lo movido.
#[tauri::command]
pub async fn check_watched(store: State<'_, Store>) -> Result<SyncReport> {
    let (vaults, watched, ignored) =
        store.read(|d| (d.vaults.clone(), d.watched.clone(), d.ignored.clone()))?;
    // Comprobar un movido abre el .kdbx (derivación de clave): fuera del hilo de la interfaz.
    blocking(move || Ok(sync_report(&vaults, &watched, &ignored, &opens_with_saved_credentials))).await
}

/// ¿Se abre el `.kdbx` de `path` con la contraseña y el fichero de clave guardados de `vault`?
fn opens_with_saved_credentials(vault: &Vault, path: &std::path::Path) -> bool {
    let probe = Vault { path: path.to_path_buf(), ..vault.clone() };
    vaultdb::open(&probe).is_ok()
}

/// La unidad (o el recurso de red) de la ruta está accesible. Si no, que falte el fichero no significa que
/// se borrara: puede ser un USB o una red desconectados.
fn root_reachable(p: &std::path::Path) -> bool {
    p.is_absolute() && p.ancestors().last().is_some_and(|r| r.exists())
}

fn sync_report(
    vaults: &[Vault],
    watched: &[PathBuf],
    ignored: &[PathBuf],
    verify: &dyn Fn(&Vault, &std::path::Path) -> bool,
) -> SyncReport {
    let known: HashSet<String> = vaults.iter().map(|v| path_key(&v.path)).collect();
    let ignored: HashSet<String> = ignored.iter().map(|p| path_key(p)).collect();

    let (mut new, mut unreachable, mut reachable) = (Vec::new(), Vec::new(), Vec::new());
    for root in watched {
        if !root.is_dir() {
            unreachable.push(root.to_string_lossy().into_owned());
            continue;
        }
        reachable.push(root.clone());
        new.extend(
            scan::scan_dir(root, &known)
                .into_iter()
                .filter(|c| !c.already && !ignored.contains(&path_key(&c.path))),
        );
    }
    // Carpetas vigiladas anidadas pueden devolver el mismo fichero dos veces.
    let mut seen = HashSet::new();
    new.retain(|c| seen.insert(path_key(&c.path)));

    // Todos los vaults registrados, no solo los de carpetas vigiladas; pero no los de una carpeta vigilada
    // inaccesible ni los de una unidad desconectada.
    let blocked: Vec<PathBuf> = watched.iter().filter(|r| !r.is_dir()).cloned().collect();
    let gone: Vec<&Vault> = vaults
        .iter()
        .filter(|v| !v.path.is_file() && root_reachable(&v.path) && !blocked.iter().any(|r| is_under(&v.path, r)))
        .collect();

    // Un vault que falta y un .kdbx nuevo con el mismo nombre de fichero: probablemente se renombró o movió
    // la carpeta. Si se abre con las credenciales guardadas, es seguro el mismo.
    let file_name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let mut moved = Vec::new();
    let mut taken: HashSet<String> = HashSet::new();
    let mut missing = Vec::new();
    for v in gone {
        let same_name: Vec<&Candidate> = new
            .iter()
            .filter(|c| file_name(&c.path) == file_name(&v.path) && !taken.contains(&path_key(&c.path)))
            .collect();
        let verified = same_name.iter().find(|c| verify(v, &c.path));
        let pick = verified.copied().or(if same_name.len() == 1 { Some(same_name[0]) } else { None });
        match pick {
            Some(c) => {
                taken.insert(path_key(&c.path));
                moved.push(Moved {
                    id: v.id.clone(),
                    client: v.client.clone(),
                    from: v.path.to_string_lossy().into_owned(),
                    to: c.path.to_string_lossy().into_owned(),
                    verified: verified.is_some(),
                });
            }
            None => missing.push(VaultView::from(v)),
        }
    }
    // Lo que se propone como movido no se propone además como nuevo.
    new.retain(|c| !taken.contains(&path_key(&c.path)));
    SyncReport { new, missing, moved, unreachable }
}

#[derive(Deserialize)]
pub struct Relocation {
    id: String,
    path: String,
}

/// Actualiza la ruta de vaults movidos o renombrados (se conservan contraseña, fichero de clave y etiquetas).
#[tauri::command]
pub fn relocate_vaults(store: State<Store>, items: Vec<Relocation>) -> Result<usize> {
    store.write(|d| {
        let mut known: HashSet<String> = d.vaults.iter().map(|v| path_key(&v.path)).collect();
        let mut done = 0;
        for it in items {
            let path = PathBuf::from(&it.path);
            if !path.is_file() || known.contains(&path_key(&path)) {
                continue;
            }
            if let Some(v) = d.vaults.iter_mut().find(|v| v.id == it.id) {
                known.remove(&path_key(&v.path));
                known.insert(path_key(&path));
                v.path = path;
                done += 1;
            }
        }
        Ok(done)
    })
}

/// Marca rutas como "no añadir" para que el seguimiento no vuelva a preguntar por ellas.
#[tauri::command]
pub fn ignore_paths(store: State<Store>, paths: Vec<String>) -> Result<()> {
    store.write(|d| {
        let mut keys: HashSet<String> = d.ignored.iter().map(|p| path_key(p)).collect();
        for p in paths {
            let p = PathBuf::from(p);
            if keys.insert(path_key(&p)) {
                d.ignored.push(p);
            }
        }
        Ok(())
    })
}

#[tauri::command]
pub fn delete_vaults(store: State<Store>, ids: Vec<String>) -> Result<usize> {
    store.write(|d| {
        let before = d.vaults.len();
        d.vaults.retain(|v| !ids.contains(&v.id));
        Ok(before - d.vaults.len())
    })
}

// ───────────────────────── Navegar un vault ─────────────────────────

/// Abre el vault con las credenciales guardadas y devuelve su árbol, sin secretos.
#[tauri::command]
pub async fn open_tree(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    session: State<'_, Session>,
    prefs: State<'_, PrefsState>,
    id: String,
) -> Result<TreeView> {
    let vault = store.read(|d| d.vaults.iter().find(|v| v.id == id).cloned())?.ok_or(AppError::NotFound)?;
    // Argon2 puede tardar segundos: fuera del hilo de la interfaz.
    let (db, file) = blocking(move || vaultdb::open_full(&vault)).await?;
    // Si mientras tanto se bloqueó la app, el vault descifrado se descarta.
    if !store.is_unlocked() {
        return Err(AppError::Locked);
    }
    let p = prefs.get();
    let tree = vaultdb::tree(&db, p.show_vault_icons);
    session.set(id.clone(), db, file);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = store.write(|d| {
        if let Some(v) = d.vaults.iter_mut().find(|v| v.id == id) {
            v.last_opened = Some(now);
        }
        Ok(())
    });
    Ok(tree)
}

#[tauri::command]
pub fn close_vault(app: tauri::AppHandle) {
    shell::close_vault(&app);
}

/// Todos los comandos que tocan el vault exigen la app desbloqueada, además de la sesión abierta.
fn require_unlocked(store: &Store) -> Result<()> {
    if store.is_unlocked() { Ok(()) } else { Err(AppError::Locked) }
}

/// Latido de actividad de la interfaz: evita el cierre por inactividad mientras se usa el vault.
#[tauri::command]
pub fn touch_vault(session: State<Session>, id: String) -> Result<()> {
    session.with(&id, |_| Ok(()))
}

#[tauri::command]
pub fn entry_detail(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<EntryDetail> {
    require_unlocked(&store)?;
    session.with(&id, |db| vaultdb::detail(db, &entry))
}

#[tauri::command]
pub fn entry_totp(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<TotpView> {
    require_unlocked(&store)?;
    session.with(&id, |db| vaultdb::totp(db, &entry))
}

#[tauri::command]
pub fn entry_history(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<Vec<VersionView>> {
    require_unlocked(&store)?;
    session.with(&id, |db| vaultdb::history(db, &entry))
}

/// Como `reveal_secret` y `copy_secret`, sobre una versión del historial.
#[tauri::command]
pub fn reveal_version_secret(
    store: State<Store>,
    session: State<Session>,
    id: String,
    entry: String,
    version: usize,
    field: String,
) -> Result<Zeroizing<String>> {
    require_unlocked(&store)?;
    if field != "password" && !field.starts_with("custom:") {
        return Err(AppError::NotFound);
    }
    session.with(&id, |db| vaultdb::version_secret(db, &entry, version, &field))
}

#[tauri::command]
pub fn copy_version_secret(
    store: State<Store>,
    session: State<Session>,
    prefs: State<PrefsState>,
    clipboard: State<Clipboard>,
    id: String,
    entry: String,
    version: usize,
    field: String,
) -> Result<()> {
    require_unlocked(&store)?;
    let text = session.with(&id, |db| vaultdb::version_secret(db, &entry, version, &field))?;
    let secs = prefs.get().clipboard_clear_secs;
    clipboard.copy_secret(&text, (secs > 0).then(|| std::time::Duration::from_secs(secs as u64)))
}

#[tauri::command]
pub async fn restore_version(app: tauri::AppHandle, id: String, entry: String, version: usize, force: bool) -> Result<Saved> {
    save_change(app, id, force, move |db, _| {
        let changed = edit::restore_version(db, &entry, version)?;
        Ok((entry, changed))
    })
    .await
}

/// Mostrar un secreto en pantalla: solo la contraseña y los campos protegidos. Lo demás ya viaja en el detalle.
#[tauri::command]
pub fn reveal_secret(
    store: State<Store>,
    session: State<Session>,
    id: String,
    entry: String,
    field: String,
) -> Result<Zeroizing<String>> {
    require_unlocked(&store)?;
    if field != "password" && !field.starts_with("custom:") {
        return Err(AppError::NotFound);
    }
    session.with(&id, |db| vaultdb::secret(db, &entry, &field))
}

/// Copia un campo al portapapeles desde Rust: el valor no pasa por la interfaz.
#[tauri::command]
pub fn copy_secret(
    store: State<Store>,
    session: State<Session>,
    prefs: State<PrefsState>,
    clipboard: State<Clipboard>,
    id: String,
    entry: String,
    field: String,
) -> Result<()> {
    require_unlocked(&store)?;
    let text = session.with(&id, |db| vaultdb::secret(db, &entry, &field))?;
    let secs = prefs.get().clipboard_clear_secs;
    clipboard.copy_secret(&text, (secs > 0).then(|| std::time::Duration::from_secs(secs as u64)))
}

/// Copia al portapapeles un informe en texto con las credenciales de las entradas elegidas, para pegarlo en
/// una herramienta de compartir secretos. El texto se construye y se copia en Rust (con las mismas
/// protecciones que «copiar»): no pasa por la interfaz. Devuelve cuántas entradas incluye.
#[tauri::command]
pub fn copy_report(
    store: State<Store>,
    session: State<Session>,
    prefs: State<PrefsState>,
    clipboard: State<Clipboard>,
    id: String,
    entries: Vec<String>,
    include_custom: bool,
    include_notes: bool,
    lang: String,
) -> Result<usize> {
    require_unlocked(&store)?;
    let opts = vaultdb::ReportOptions { include_custom, include_notes };
    let text = session.with(&id, |db| vaultdb::report(db, &entries, opts, &lang))?;
    let secs = prefs.get().clipboard_clear_secs;
    clipboard.copy_secret(&text, (secs > 0).then(|| std::time::Duration::from_secs(secs as u64)))?;
    Ok(entries.len())
}

/// Copia al portapapeles un texto elegido en la interfaz (p. ej. la contraseña de un fichero exportado,
/// que no viene del vault): se trata igual que un secreto para heredar el borrado automático y quedar
/// fuera del historial del portapapeles de Windows.
#[tauri::command]
pub fn copy_text(prefs: State<PrefsState>, clipboard: State<Clipboard>, text: String) -> Result<()> {
    let secs = prefs.get().clipboard_clear_secs;
    clipboard.copy_secret(&text, (secs > 0).then(|| std::time::Duration::from_secs(secs as u64)))
}

/// Guarda un adjunto. El diálogo «Guardar como» lo abre Rust: la ruta nunca la decide la interfaz.
#[tauri::command]
pub async fn save_attachment(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    session: State<'_, Session>,
    id: String,
    entry: String,
    name: String,
) -> Result<bool> {
    use tauri_plugin_dialog::DialogExt;
    require_unlocked(&store)?;
    let data = session.with(&id, |db| vaultdb::attachment(db, &entry, &name))?;
    let suggested = attach::safe_file_name(&name);
    blocking(move || {
        let Some(target) = app.dialog().file().set_file_name(&suggested).blocking_save_file() else {
            return Ok(false);
        };
        let path = target.into_path().map_err(|_| AppError::msg("io"))?;
        attach::write_attachment(&path, &data)?;
        Ok(true)
    })
    .await
}

/// Exporta una carpeta (con todo su contenido, recursivamente) a un fichero `.kdbx` nuevo y propio,
/// cifrado con `password`. El vault de origen no se toca; el cuadro «Guardar como» lo abre Rust.
#[tauri::command]
pub async fn export_group(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    session: State<'_, Session>,
    id: String,
    group: String,
    vault_name: String,
    title: String,
    password: String,
) -> Result<bool> {
    use tauri_plugin_dialog::DialogExt;
    require_unlocked(&store)?;
    let password = Zeroizing::new(password);
    let bytes = session.with(&id, |db| export::export_group(db, &group, &vault_name, &password))?;
    let suggested = format!("{}.kdbx", attach::safe_file_name(&title));
    blocking(move || {
        let Some(target) = app.dialog().file().add_filter("KeePass", &["kdbx"]).set_file_name(&suggested).blocking_save_file() else {
            return Ok(false);
        };
        let path = target.into_path().map_err(|_| AppError::msg("io"))?;
        std::fs::write(&path, &bytes)?;
        Ok(true)
    })
    .await
}

/// Exporta una sola entrada, suelta, a un fichero `.kdbx` nuevo y propio.
#[tauri::command]
pub async fn export_entry(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    session: State<'_, Session>,
    id: String,
    entry: String,
    vault_name: String,
    title: String,
    password: String,
) -> Result<bool> {
    use tauri_plugin_dialog::DialogExt;
    require_unlocked(&store)?;
    let password = Zeroizing::new(password);
    let bytes = session.with(&id, |db| export::export_entry(db, &entry, &vault_name, &password))?;
    let suggested = format!("{}.kdbx", attach::safe_file_name(&title));
    blocking(move || {
        let Some(target) = app.dialog().file().add_filter("KeePass", &["kdbx"]).set_file_name(&suggested).blocking_save_file() else {
            return Ok(false);
        };
        let path = target.into_path().map_err(|_| AppError::msg("io"))?;
        std::fs::write(&path, &bytes)?;
        Ok(true)
    })
    .await
}

// ───────────────────────── Editar y añadir ─────────────────────────

fn vault_by_id(store: &Store, id: &str) -> Result<Vault> {
    store.read(|d| d.vaults.iter().find(|v| v.id == id).cloned())?.ok_or(AppError::NotFound)
}

/// Comprueba si el vault abierto se puede reescribir sin perder nada y, si es así, habilita la edición.
#[tauri::command]
pub async fn edit_status(store: State<'_, Store>, session: State<'_, Session>, id: String) -> Result<EditStatus> {
    require_unlocked(&store)?;
    let vault = vault_by_id(&store, &id)?;
    let file = session.file(&id)?;
    let known = session.is_compatible(&file);
    let checked = blocking(move || {
        let (data, key) = vaultdb::read(&vault)?;
        if edit::fingerprint(&data) != file {
            return Err(AppError::msg("editChanged"));
        }
        if std::fs::metadata(&vault.path)?.permissions().readonly() {
            return Err(AppError::msg("editReadOnlyFile"));
        }
        if !known {
            edit::check_compatible(&data, &key)?;
        }
        Ok(edit::needs_upgrade(&data))
    })
    .await;
    let status = match checked {
        Ok(upgrade) => {
            let recycle_bin = session.with(&id, |db| Ok(edit::uses_recycle_bin(db)))?;
            EditStatus { editable: true, upgrade, recycle_bin, reason: None }
        }
        Err(e) => EditStatus { reason: Some(e), ..Default::default() },
    };
    if status.editable {
        session.remember_compatible(file);
    }
    session.set_editable(&id, status.editable)?;
    Ok(status)
}

#[tauri::command]
pub fn entry_for_edit(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<EntryForm> {
    require_unlocked(&store)?;
    session.with(&id, |db| vaultdb::form(db, &entry))
}

#[derive(Serialize)]
pub struct Saved {
    tree: TreeView,
    /// Lo creado o modificado.
    id: String,
}

/// Aplica un cambio sobre una copia, la cifra, la verifica y sustituye el fichero. `change` devuelve el
/// identificador afectado y si de verdad cambió algo. Con `force` se guarda aunque KeePassXC lo tenga abierto.
async fn save_change(
    app: tauri::AppHandle,
    id: String,
    force: bool,
    change: impl FnOnce(&mut ::keepass::db::Database, &[Zeroizing<String>]) -> Result<(String, bool)> + Send + 'static,
) -> Result<Saved> {
    require_unlocked(&app.state::<Store>())?;
    let vault = vault_by_id(&app.state::<Store>(), &id)?;
    let icons = app.state::<PrefsState>().get().show_vault_icons;
    // Cifrar tarda (Argon2): fuera del hilo de la interfaz.
    blocking(move || {
        let session = app.state::<Session>();
        let _one_at_a_time = session.save_lock();
        let mut snap = session.snapshot(&id)?;
        let (target, changed) = change(&mut snap.db, &snap.scanned)?;
        if changed {
            if !force && edit::keepassxc_lock(&vault.path) {
                return Err(AppError::msg("editLocked"));
            }
            let (_, key) = vaultdb::read(&vault)?;
            let (bytes, written) = edit::serialize(&snap.db, &key)?;
            // Si mientras tanto se bloqueó la app, no se escribe.
            require_unlocked(&app.state::<Store>())?;
            edit::replace_vault(&vault.path, &snap.file, &bytes, !snap.backed_up)?;
            // Lo que escribe la app ya se ha verificado al generarlo.
            session.remember_compatible(edit::fingerprint(&bytes));
            session.saved(&id, written, edit::fingerprint(&bytes))?;
        }
        let tree = session.with(&id, |db| Ok(vaultdb::tree(db, icons)))?;
        Ok(Saved { tree, id: target })
    })
    .await
}

/// Modifica la entrada `entry` o, si no se indica, crea una en `group`.
#[tauri::command]
pub async fn save_entry(
    app: tauri::AppHandle,
    id: String,
    entry: Option<String>,
    group: Option<String>,
    input: EntryInput,
    force: bool,
) -> Result<Saved> {
    save_change(app, id, force, move |db, scanned| match entry {
        Some(entry) => {
            let changed = edit::update_entry(db, &entry, &input, scanned)?;
            Ok((entry, changed))
        }
        None => {
            let group = group.ok_or(AppError::NotFound)?;
            Ok((edit::add_entry(db, &group, &input, scanned)?, true))
        }
    })
    .await
}

#[tauri::command]
pub async fn add_group(app: tauri::AppHandle, id: String, parent: String, name: String, force: bool) -> Result<Saved> {
    save_change(app, id, force, move |db, _| Ok((edit::add_group(db, &parent, &name)?, true))).await
}

/// Cómo confirma el usuario que es él antes de eliminar algo.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Identity {
    Password { password: String },
    Hello,
}

/// La contraseña maestra o Windows Hello. Se comprueba aquí, en la misma orden que elimina.
async fn confirm_identity(app: &tauri::AppHandle, identity: Identity) -> Result<()> {
    let app = app.clone();
    let hello = app.state::<Hello>().inner().clone();
    blocking(move || {
        let password = match identity {
            Identity::Password { password } => Zeroizing::new(password),
            Identity::Hello => hello.unlock()?,
        };
        app.state::<Store>().verify(&password)
    })
    .await
}

enum Doomed {
    Entry(String),
    Group(String),
}

async fn delete(app: tauri::AppHandle, id: String, doomed: Doomed, identity: Identity, force: bool) -> Result<Saved> {
    require_unlocked(&app.state::<Store>())?;
    // Antes de pedir la confirmación, para no pedirla dos veces.
    let vault = vault_by_id(&app.state::<Store>(), &id)?;
    if !force && edit::keepassxc_lock(&vault.path) {
        return Err(AppError::msg("editLocked"));
    }
    confirm_identity(&app, identity).await?;
    save_change(app, id, force, move |db, _| {
        let parent = match doomed {
            Doomed::Entry(entry) => edit::delete_entry(db, &entry)?,
            Doomed::Group(group) => edit::delete_group(db, &group)?,
        };
        Ok((parent, true))
    })
    .await
}

#[tauri::command]
pub async fn delete_entry(app: tauri::AppHandle, id: String, entry: String, identity: Identity, force: bool) -> Result<Saved> {
    delete(app, id, Doomed::Entry(entry), identity, force).await
}

/// Solo carpetas vacías.
#[tauri::command]
pub async fn delete_group(app: tauri::AppHandle, id: String, group: String, identity: Identity, force: bool) -> Result<Saved> {
    delete(app, id, Doomed::Group(group), identity, force).await
}

#[tauri::command]
pub fn trash_tree(store: State<Store>, session: State<Session>, prefs: State<PrefsState>, id: String) -> Result<vaultdb::TreeView> {
    require_unlocked(&store)?;
    let icons = prefs.get().show_vault_icons;
    session.with(&id, |db| Ok(vaultdb::trash_tree(db, icons)))
}

#[tauri::command]
pub fn trash_entry(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<vaultdb::VersionView> {
    require_unlocked(&store)?;
    session.with(&id, |db| vaultdb::current_view(db, &entry))
}

#[tauri::command]
pub async fn restore_item(app: tauri::AppHandle, id: String, item: String, force: bool) -> Result<Saved> {
    save_change(app, id, force, move |db, _| Ok((edit::restore_item(db, &item)?, true))).await
}

/// Elimina definitivamente `item` de la papelera o, si no se indica, la vacía. Pide confirmar la identidad.
#[tauri::command]
pub async fn purge_trash(app: tauri::AppHandle, id: String, item: Option<String>, identity: Identity, force: bool) -> Result<Saved> {
    require_unlocked(&app.state::<Store>())?;
    let vault = vault_by_id(&app.state::<Store>(), &id)?;
    if !force && edit::keepassxc_lock(&vault.path) {
        return Err(AppError::msg("editLocked"));
    }
    confirm_identity(&app, identity).await?;
    save_change(app, id, force, move |db, _| {
        let changed = match &item {
            Some(item) => edit::purge_item(db, item).map(|_| true)?,
            None => edit::empty_trash(db),
        };
        Ok((String::new(), changed))
    })
    .await
}

/// Lee los códigos QR de la pantalla. La ventana se oculta mientras tanto y la semilla se queda en Rust.
#[tauri::command]
pub async fn scan_qr(app: tauri::AppHandle, id: String) -> Result<Vec<qr::ScannedOtp>> {
    require_unlocked(&app.state::<Store>())?;
    let window = app.get_webview_window("main").ok_or(AppError::NotFound)?;
    let _ = window.hide();
    let found = blocking(|| {
        // Margen para que Windows termine de quitar la ventana de la pantalla.
        std::thread::sleep(std::time::Duration::from_millis(400));
        qr::scan_screen()
    })
    .await;
    let _ = window.show();
    let _ = window.set_focus();
    let (uris, views) = found?;
    app.state::<Session>().set_scanned(&id, uris)?;
    Ok(views)
}

#[tauri::command]
pub fn has_backup(store: State<Store>, id: String) -> Result<bool> {
    let vault = vault_by_id(&store, &id)?;
    Ok(edit::backup_path(&vault.path).is_file())
}

/// Sustituye el vault por su `.bak`, comprobando antes que el `.bak` se abre.
#[tauri::command]
pub async fn restore_backup(app: tauri::AppHandle, store: State<'_, Store>, id: String) -> Result<()> {
    require_unlocked(&store)?;
    let vault = vault_by_id(&store, &id)?;
    shell::close_vault(&app);
    blocking(move || {
        let backup = Vault { path: edit::backup_path(&vault.path), ..vault.clone() };
        vaultdb::open(&backup)?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        edit::restore_backup(&vault.path, stamp)
    })
    .await
}

/// Abre un enlace del vault en el navegador. Solo `http`, `https` y `mailto`.
#[tauri::command]
pub fn open_link(app: tauri::AppHandle, store: State<Store>, url: String) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    require_unlocked(&store)?;
    let url = attach::safe_link(&url).ok_or(AppError::msg("linkBlocked"))?;
    app.opener().open_url(url, None::<&str>).map_err(|e| AppError::Invalid(e.to_string()))
}

/// Copia al portapapeles el campo elegido como contraseña (solo `password` o un campo personalizado).
fn copy_password_field(
    session: &Session,
    prefs: &PrefsState,
    clipboard: &Clipboard,
    id: &str,
    entry: &str,
    field: Option<&str>,
) -> Result<()> {
    let Some(field) = field else { return Ok(()) };
    if field != "password" && !field.starts_with("custom:") {
        return Err(AppError::NotFound);
    }
    let text = session.with(id, |db| vaultdb::secret(db, entry, field))?;
    let secs = prefs.get().clipboard_clear_secs;
    clipboard.copy_secret(&text, (secs > 0).then(|| std::time::Duration::from_secs(secs as u64)))
}

/// Puerto indicado en un campo personalizado (`SSH-PORT`, `RDP-PORT`). Si el campo falta o está vacío se usa el
/// predeterminado; si tiene algo que no es un puerto válido se avisa en vez de conectar a otro sitio.
fn port_field(session: &Session, id: &str, entry: &str, name: &str) -> Result<Option<u16>> {
    match session.with(id, |db| vaultdb::custom_text(db, entry, name))? {
        None => Ok(None),
        Some(raw) => attach::parse_port(&raw).map(Some).ok_or(AppError::msg_arg("portInvalid", name)),
    }
}

/// Usuario, host y puerto opcional de Escritorio remoto de una entrada, calculados en Rust con los datos del vault.
fn rdp_parts_of(session: &Session, id: &str, entry: &str) -> Result<(String, String, Option<u16>)> {
    let (user, url) = session.with(id, |db| {
        Ok((vaultdb::secret(db, entry, "username")?, vaultdb::secret(db, entry, "url")?))
    })?;
    let (user, host) = attach::rdp_parts(&user, &url).ok_or(AppError::msg("rdpInvalid"))?;
    Ok((user, host, port_field(session, id, entry, "RDP-PORT")?))
}

#[tauri::command]
pub fn rdp_target(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<String> {
    require_unlocked(&store)?;
    let (user, host, port) = rdp_parts_of(&session, &id, &entry)?;
    Ok(match port {
        Some(p) => format!("{user}@{host}:{p}"),
        None => format!("{user}@{host}"),
    })
}

/// Abre Escritorio remoto (`mstsc`) contra el host de la URL con el usuario de la entrada. `mstsc` no admite
/// el usuario por parámetro, así que se escribe un `.rdp` temporal solo con dirección y usuario (nunca la
/// contraseña, que se copia al portapapeles si se elige) y se borra poco después de lanzarlo.
#[tauri::command]
pub fn open_rdp(
    store: State<Store>,
    session: State<Session>,
    prefs: State<PrefsState>,
    clipboard: State<Clipboard>,
    id: String,
    entry: String,
    password_field: Option<String>,
) -> Result<()> {
    require_unlocked(&store)?;
    let (user, host, port) = rdp_parts_of(&session, &id, &entry)?;
    #[cfg(windows)]
    {
        use std::time::Duration;
        let dir = std::env::temp_dir().join("kpmanager-rdp");
        std::fs::create_dir_all(&dir).map_err(|_| AppError::msg("rdpFailed"))?;
        // Restos de ejecuciones anteriores.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for f in rd.flatten() {
                let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > Duration::from_secs(300));
                if old {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        copy_password_field(&session, &prefs, &clipboard, &id, &entry, password_field.as_deref())?;
        let file = dir.join(format!("{}.rdp", uuid::Uuid::new_v4()));
        let mut rdp = format!("full address:s:{host}\r\nusername:s:{user}\r\n");
        if let Some(p) = port {
            rdp.push_str(&format!("server port:i:{p}\r\n"));
        }
        std::fs::write(&file, rdp).map_err(|_| AppError::msg("rdpFailed"))?;
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let exe = std::path::Path::new(&root).join("System32").join("mstsc.exe");
        match std::process::Command::new(exe).arg(&file).spawn() {
            Ok(_) => {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(30));
                    let _ = std::fs::remove_file(file);
                });
                Ok(())
            }
            Err(_) => {
                let _ = std::fs::remove_file(&file);
                Err(AppError::msg("rdpFailed"))
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (user, host, port, password_field, prefs, clipboard);
        Err(AppError::msg("rdpFailed"))
    }
}

/// Destino SSH (`usuario@host`) de una entrada, calculado en Rust con los datos del vault: la interfaz
/// solo lo muestra para confirmar.
fn ssh_target_of(session: &Session, id: &str, entry: &str) -> Result<(String, Option<u16>)> {
    let (user, url) = session.with(id, |db| {
        Ok((vaultdb::secret(db, entry, "username")?, vaultdb::secret(db, entry, "url")?))
    })?;
    let target = attach::ssh_target(&user, &url).ok_or(AppError::msg("sshInvalid"))?;
    Ok((target, port_field(session, id, entry, "SSH-PORT")?))
}

#[tauri::command]
pub fn ssh_target(store: State<Store>, session: State<Session>, id: String, entry: String) -> Result<String> {
    require_unlocked(&store)?;
    let (target, port) = ssh_target_of(&session, &id, &entry)?;
    // Lo que se muestra al confirmar es la orden tal como se lanzará.
    Ok(match port {
        Some(p) => format!("-p {p} {target}"),
        None => target,
    })
}

/// Abre una consola con `ssh usuario@host`. El destino sale de los datos del vault, validados; se lanza
/// sin pasar cadenas de la interfaz y, como los dos tramos solo llevan caracteres corrientes, nada que
/// `cmd` pueda interpretar.
#[tauri::command]
pub fn open_ssh(
    store: State<Store>,
    session: State<Session>,
    prefs: State<PrefsState>,
    clipboard: State<Clipboard>,
    id: String,
    entry: String,
    password_field: Option<String>,
) -> Result<()> {
    require_unlocked(&store)?;
    let (target, port) = ssh_target_of(&session, &id, &entry)?;
    // Contraseña: el campo elegido se copia (desde Rust, con las protecciones del portapapeles y su
    // borrado automático) para pegarlo en el aviso de `ssh`.
    let copy_ssh_password = || copy_password_field(&session, &prefs, &clipboard, &id, &entry, password_field.as_deref());
    let settings = prefs.get();
    if settings.ssh_client == "putty" {
        // PuTTY se lanza directamente (sin intérprete de órdenes): `putty.exe -ssh usuario@host`. El usuario
        // empieza por letra, número o «_», así que nunca se toma por una opción.
        let exe = settings.putty_path.map(PathBuf::from).filter(|p| is_putty(p)).ok_or(AppError::msg("puttyMissing"))?;
        copy_ssh_password()?;
        return std::process::Command::new(exe)
            .args(["-ssh"])
            .args(port.iter().flat_map(|p| ["-P".to_owned(), p.to_string()]))
            .arg(&target)
            .spawn()
            .map(|_| ())
            .map_err(|_| AppError::msg("sshFailed"));
    }
    copy_ssh_password()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        // `ssh` devuelve el código de salida de la sesión remota (cualquier valor al cerrar con normalidad)
        // y 255 si falla la conexión o la autenticación. Solo en ese caso la ventana espera una tecla
        // para poder leer el error; si no, se cierra al terminar la sesión.
        std::process::Command::new("cmd")
            .raw_arg(format!(
                "/c ssh{} {target} & if errorlevel 255 pause",
                port.map(|p| format!(" -p {p}")).unwrap_or_default()
            ))
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
            .map_err(|_| AppError::msg("sshFailed"))
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Err(AppError::msg("sshFailed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn ignored_vaults_are_not_proposed_again() {
        let dir = tempfile::tempdir().unwrap();
        for c in ["A", "B", "C"] {
            fs::create_dir(dir.path().join(c)).unwrap();
            fs::write(dir.path().join(c).join("x.kdbx"), b"").unwrap();
        }
        let a = dir.path().join("A").join("x.kdbx");
        let b = dir.path().join("B").join("x.kdbx");
        let c = dir.path().join("C").join("x.kdbx");
        let vault = Vault { id: "1".into(), client: "A".into(), path: a, ..Default::default() };
        let watched = [dir.path().to_path_buf()];

        // B ignorado (escrito con otra forma de la misma ruta), C pendiente.
        let alt_b = PathBuf::from(b.to_string_lossy().replace('\\', "/"));
        let r = sync_report(&[vault.clone()], &watched, &[alt_b], &|_, _| false);
        let found: Vec<_> = r.new.iter().map(|x| x.path.clone()).collect();
        assert_eq!(found, vec![c.clone()]);

        // Sin ignorados se proponen B y C.
        assert_eq!(sync_report(&[vault], &watched, &[], &|_, _| false).new.len(), 2);
    }

    #[test]
    fn renamed_folders_are_proposed_as_moved_not_as_new_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Acme SL")).unwrap();
        fs::write(dir.path().join("Acme SL").join("acme.kdbx"), b"").unwrap();
        // Registrado cuando la carpeta se llamaba "Acme".
        let old = dir.path().join("Acme").join("acme.kdbx");
        let vault = Vault { id: "1".into(), client: "Acme".into(), path: old.clone(), ..Default::default() };
        let watched = [dir.path().to_path_buf()];

        let r = sync_report(&[vault.clone()], &watched, &[], &|_, _| true);
        assert!(r.new.is_empty() && r.missing.is_empty(), "ni nuevo ni desaparecido");
        assert_eq!(r.moved.len(), 1);
        assert!(r.moved[0].verified && r.moved[0].to.ends_with("acme.kdbx") && r.moved[0].to.contains("Acme SL"));

        // Sin poder comprobarlo (no abre con lo guardado), se propone igual pero sin verificar.
        let r = sync_report(&[vault.clone()], &watched, &[], &|_, _| false);
        assert_eq!((r.moved.len(), r.moved[0].verified), (1, false));

        // Con otro nombre de fichero no se adivina: uno desaparecido y otro nuevo.
        fs::rename(dir.path().join("Acme SL").join("acme.kdbx"), dir.path().join("Acme SL").join("otro.kdbx")).unwrap();
        let r = sync_report(&[vault], &watched, &[], &|_, _| true);
        assert_eq!((r.moved.len(), r.missing.len(), r.new.len()), (0, 1, 1));
    }

    #[test]
    fn vaults_outside_watched_folders_are_checked_too() {
        let dir = tempfile::tempdir().unwrap();
        let present = dir.path().join("a.kdbx");
        fs::write(&present, b"").unwrap();
        let vaults = [
            Vault { id: "1".into(), client: "Está".into(), path: present, ..Default::default() },
            Vault { id: "2".into(), client: "Borrado".into(), path: dir.path().join("b.kdbx"), ..Default::default() },
            // Unidad que no existe (USB desconectado): no se da por borrado.
            Vault { id: "3".into(), client: "USB".into(), path: PathBuf::from(r"Q:\no\existe.kdbx"), ..Default::default() },
        ];
        let r = sync_report(&vaults, &[], &[], &|_, _| false);
        let ids: Vec<_> = r.missing.iter().map(|v| v.id.clone()).collect();
        if std::path::Path::new(r"Q:\").exists() {
            return; // en un equipo con unidad Q: la prueba de la unidad desconectada no aplica
        }
        assert_eq!(ids, ["2"]);
    }
}

// ---------------------------------------------------------------------------------------------
// Exportar / importar configuración

/// Guarda todos los datos y preferencias en `path`, cifrados con la contraseña maestra actual.
#[tauri::command]
pub fn export_config(store: State<Store>, prefs: State<PrefsState>, path: String) -> Result<()> {
    let data = store.read(|d| d.clone())?;
    let plain = backup::pack(&data, &prefs.get())?;
    let blob = store.seal(&plain)?;
    std::fs::write(&path, blob)?;
    Ok(())
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ImportMode {
    /// Añade lo que falta; lo existente no se toca.
    Merge,
    /// Sustituye todos los datos y preferencias por los del fichero.
    Replace,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    /// Vaults nuevos (modo combinar) o total de vaults tras reemplazar.
    vaults: usize,
    /// Carpetas en seguimiento nuevas (combinar) o total tras reemplazar.
    folders: usize,
    replaced: bool,
}

/// Abre un fichero exportado con la contraseña con la que se exportó (`password`, no la actual).
#[tauri::command]
pub fn import_config(
    app: tauri::AppHandle,
    store: State<Store>,
    prefs: State<PrefsState>,
    path: String,
    password: String,
    mode: ImportMode,
) -> Result<ImportSummary> {
    let password = Zeroizing::new(password);
    let blob = std::fs::read(&path)?;
    let (_, plain) = Keys::decrypt(&password, &blob)?;
    let incoming = backup::unpack(&plain)?;

    let summary = store.write(|d| match mode {
        ImportMode::Merge => {
            let added = backup::merge(d, &incoming.data);
            Ok(ImportSummary { vaults: added.vaults, folders: added.folders, replaced: false })
        }
        ImportMode::Replace => {
            *d = incoming.data.clone();
            backup::sanitize_for_this_machine(d);
            Ok(ImportSummary { vaults: d.vaults.len(), folders: d.watched.len(), replaced: true })
        }
    })?;

    if mode == ImportMode::Replace {
        // Las preferencias vienen del otro equipo: el atajo puede no estar libre aquí, y entonces se conserva el actual.
        let current = prefs.get();
        let mut next = incoming.prefs;
        if shell::change_shortcut(&app, current.shortcut.as_deref(), next.shortcut.as_deref()).is_err() {
            let _ = shell::change_shortcut(&app, None, current.shortcut.as_deref());
            next.shortcut = current.shortcut;
        }
        prefs.update(|p| *p = next)?;
    }
    Ok(summary)
}

// ---------------------------------------------------------------------------------------------
// Inicio automático con el sistema

use tauri_plugin_autostart::ManagerExt;

/// ¿Arranca con el sistema? La fuente de verdad es el propio sistema (registro de Windows), no un fichero nuestro.
#[tauri::command]
pub fn autostart_status(app: tauri::AppHandle) -> Result<bool> {
    app.autolaunch().is_enabled().map_err(|e| AppError::Invalid(e.to_string()))
}

#[tauri::command]
pub fn set_autostart(app: tauri::AppHandle, enabled: bool) -> Result<bool> {
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(|e| AppError::Invalid(e.to_string()))?;
    al.is_enabled().map_err(|e| AppError::Invalid(e.to_string()))
}
