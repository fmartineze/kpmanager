//! Editar y añadir dentro de un `.kdbx`. Es la única parte de la app que escribe en un vault.
//!
//! Reglas:
//! - Solo KDBX 4 que supere la **autocomprobación**: se guarda en memoria y se compara con el original;
//!   si algo se perdería, el vault se queda en solo lectura.
//! - Antes del primer guardado de cada apertura se copia el fichero a `<nombre>.kdbx.bak`.
//! - Se escribe en un temporal, se verifica reabriéndolo y solo entonces sustituye al original.
//! - Si el fichero cambió desde que se abrió, no se toca.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use keepass::config::{DatabaseVersion, KdfConfig};
use keepass::db::{Database, Entry, EntryId, EntryRef, GroupId, History, Icon, TOTP, Times, Value, fields};
use keepass::DatabaseKey;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{AppError, Result};
use crate::vaultdb::{is_custom_field, parse_entry_id, parse_group_id};

const MAX_TITLE: usize = 1024;
const MAX_VALUE: usize = 256 * 1024;
const MAX_CUSTOM: usize = 200;
const MAX_TAGS: usize = 64;
/// Iconos estándar de KeePass para lo que se crea aquí (los mismos que usa KeePassXC).
const ICON_ENTRY: usize = 0;
const ICON_FOLDER: usize = 48;
const ICON_TRASH: usize = 43;

pub type Fingerprint = [u8; 32];

pub fn fingerprint(data: &[u8]) -> Fingerprint {
    Sha256::digest(data).into()
}

// ───────────────────────── Datos que llegan de la interfaz ─────────────────────────

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomInput {
    pub name: String,
    /// Nombre que tenía el campo; `None` si es nuevo.
    pub original: Option<String>,
    /// `None` = conservar el valor actual (los protegidos no viajan a la interfaz).
    pub value: Option<String>,
    pub protected: bool,
}

#[derive(Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TotpInput {
    #[default]
    Keep,
    Remove,
    /// Clave en Base32 o dirección `otpauth://` pegada a mano.
    Manual { secret: String },
    /// Uno de los códigos leídos de la pantalla; la semilla se quedó en Rust.
    Scanned { index: usize },
}

/// Cambios de una entrada. En cada campo, `None` significa «no tocar».
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct EntryInput {
    pub title: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub url: Option<String>,
    pub notes: Option<String>,
    pub tags: Option<Vec<String>>,
    /// Lista completa de campos personalizados: los que falten se quitan.
    pub custom: Option<Vec<CustomInput>>,
    pub totp: TotpInput,
}

// ───────────────────────── Validación ─────────────────────────

/// Caracteres que XML no admite: guardarlos dejaría el fichero ilegible.
fn check_text(s: &str, max: usize, multiline: bool) -> Result<()> {
    if s.len() > max {
        return Err(AppError::msg("editTooLong"));
    }
    let bad = |c: char| {
        matches!(c, '\u{fffe}' | '\u{ffff}') || (c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
    };
    if s.chars().any(bad) {
        return Err(AppError::msg("editBadChars"));
    }
    Ok(())
}

/// ¿La dirección dice cuántos dígitos tiene el código?
fn has_digits(uri: &str) -> bool {
    uri.split_once('?').is_some_and(|(_, query)| query.split('&').any(|p| p.starts_with("digits=")))
}

/// Interpreta una dirección `otpauth://`. **Sin `digits` son 6**, como manda el estándar y hace KeePassXC (la
/// librería supone 8). Un periodo 0 o una cantidad de dígitos absurda harían fallar el cálculo: se rechazan.
pub fn parse_totp(uri: &str) -> Result<TOTP> {
    let bad = || AppError::msg("totpInvalid");
    let mut totp: TOTP = uri.parse().map_err(|_| bad())?;
    if !has_digits(uri) {
        totp.digits = 6;
    }
    if totp.period == 0 || !(1..=9).contains(&totp.digits) {
        return Err(bad());
    }
    Ok(totp)
}

/// Deja escritos los 6 dígitos cuando no venían, para que ningún programa suponga otra cosa.
fn with_digits(uri: &str) -> Zeroizing<String> {
    Zeroizing::new(if has_digits(uri) { uri.to_owned() } else { format!("{uri}&digits=6") })
}

/// Dirección `otpauth://totp/…` utilizable. Se acotan periodo y dígitos: valores absurdos harían fallar el
/// cálculo del código.
pub fn check_totp_uri(uri: &str) -> Result<()> {
    let bad = || AppError::msg("totpInvalid");
    check_text(uri, 4096, false)?;
    if !uri.starts_with("otpauth://totp/") {
        return Err(bad());
    }
    let totp = parse_totp(uri)?;
    if totp.get_secret().is_empty() || !(6..=8).contains(&totp.digits) || totp.period > 3600 {
        return Err(bad());
    }
    Ok(())
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Lo tecleado a mano: una dirección completa o la clave en Base32 (con o sin espacios).
fn manual_totp(secret: &str, label: &str) -> Result<Zeroizing<String>> {
    let secret = secret.trim();
    if secret.starts_with("otpauth://") {
        check_totp_uri(secret)?;
        return Ok(with_digits(secret));
    }
    let key: Zeroizing<String> = Zeroizing::new(
        secret.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '=').map(|c| c.to_ascii_uppercase()).collect(),
    );
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_uppercase() || ('2'..='7').contains(&c)) {
        return Err(AppError::msg("totpInvalid"));
    }
    let label = if label.trim().is_empty() { "KP Manager" } else { label.trim() };
    let uri = Zeroizing::new(format!(
        "otpauth://totp/{}?secret={}&period=30&digits=6",
        percent_encode(label),
        key.as_str()
    ));
    check_totp_uri(&uri)?;
    Ok(uri)
}

// ───────────────────────── Cambios ─────────────────────────

/// ¿El grupo es la papelera o está dentro de ella?
fn in_recycle_bin(db: &Database, id: GroupId) -> bool {
    let Some(bin) = db.recycle_bin().map(|g| g.id()) else { return false };
    let mut current = Some(id);
    for _ in 0..1024 {
        match current {
            Some(g) if g == bin => return true,
            Some(g) => current = db.group(g).and_then(|g| g.parent().map(|p| p.id())),
            None => return false,
        }
    }
    true
}

fn target_group(db: &Database, id: &str) -> Result<GroupId> {
    let id = parse_group_id(id)?;
    if db.group(id).is_none() || in_recycle_bin(db, id) {
        return Err(AppError::NotFound);
    }
    Ok(id)
}

/// Crea una carpeta dentro de `parent` y devuelve su identificador.
pub fn add_group(db: &mut Database, parent: &str, name: &str) -> Result<String> {
    let parent = target_group(db, parent)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::msg("editNameRequired"));
    }
    check_text(name, MAX_TITLE, false)?;
    let mut parent = db.group_mut(parent).ok_or(AppError::NotFound)?;
    let mut group = parent.add_group();
    group.name = name.to_owned();
    group.set_icon_builtin(ICON_FOLDER);
    group.times = Times::new();
    Ok(group.id().uuid().simple().to_string())
}

/// Sustituye el valor conservando la protección que tuviera el campo (`default` si es nuevo).
fn set_field(map: &mut HashMap<String, Value<String>>, name: &str, value: &str, default: bool) {
    let protected = map.get(name).map_or(default, |v| v.is_protected());
    let value = if protected { Value::protected(value.to_owned()) } else { Value::unprotected(value.to_owned()) };
    map.insert(name.to_owned(), value);
}

fn is_totp_field(name: &str) -> bool {
    name.eq_ignore_ascii_case(fields::OTP) || name.starts_with("TimeOtp-") || name.starts_with("TOTP ")
}

/// Los campos tal como quedarían tras aplicar `input`.
fn new_fields(
    old: &HashMap<String, Value<String>>,
    input: &EntryInput,
    scanned: &[Zeroizing<String>],
) -> Result<HashMap<String, Value<String>>> {
    let mut out = old.clone();
    let standard = [
        (fields::TITLE, &input.title, MAX_TITLE, false, false),
        (fields::USERNAME, &input.username, MAX_TITLE * 8, false, false),
        (fields::PASSWORD, &input.password, MAX_VALUE, false, true),
        (fields::URL, &input.url, MAX_TITLE * 8, false, false),
        (fields::NOTES, &input.notes, MAX_VALUE, true, false),
    ];
    for (name, value, max, multiline, protect) in standard {
        let Some(value) = value else { continue };
        check_text(value, max, multiline)?;
        // Un campo que no existía y sigue vacío no es un cambio.
        if old.contains_key(name) || !value.is_empty() {
            set_field(&mut out, name, value, protect);
        }
    }

    if let Some(custom) = &input.custom {
        if custom.len() > MAX_CUSTOM {
            return Err(AppError::msg("editTooLong"));
        }
        out.retain(|k, _| !is_custom_field(k));
        for c in custom {
            let name = c.name.trim();
            // Un nombre antiguo con espacios alrededor se conserva tal cual si no se cambia.
            let name = match &c.original {
                Some(o) if o.trim() == name => o.as_str(),
                _ => name,
            };
            if name.is_empty() {
                return Err(AppError::msg("editNameRequired"));
            }
            check_text(name, MAX_TITLE, false)?;
            if !is_custom_field(name) || out.contains_key(name) {
                return Err(AppError::msg_arg("editFieldName", name));
            }
            let previous = c.original.as_ref().and_then(|o| old.get(o));
            let value = match (&c.value, previous) {
                (Some(v), _) => {
                    check_text(v, MAX_VALUE, true)?;
                    v.clone()
                }
                (None, Some(p)) => p.get().clone(),
                (None, None) => String::new(),
            };
            let value = if c.protected { Value::protected(value) } else { Value::unprotected(value) };
            out.insert(name.to_owned(), value);
        }
    }

    let title = out.get(fields::TITLE).map(|v| v.get().clone()).unwrap_or_default();
    let totp = match &input.totp {
        TotpInput::Keep => None,
        TotpInput::Remove => Some(None),
        TotpInput::Manual { secret } => Some(Some(manual_totp(secret, &title)?)),
        TotpInput::Scanned { index } => {
            let uri = scanned.get(*index).ok_or(AppError::msg("qrExpired"))?;
            check_totp_uri(uri)?;
            Some(Some(with_digits(uri)))
        }
    };
    if let Some(totp) = totp {
        out.retain(|k, _| !is_totp_field(k));
        if let Some(uri) = totp {
            out.insert(fields::OTP.to_owned(), Value::protected(uri.to_string()));
        }
    }
    Ok(out)
}

fn clean_tags(tags: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    // `;` y `,` separan etiquetas dentro del fichero.
    for t in tags.iter().flat_map(|t| t.split([';', ','])) {
        let t = t.trim();
        check_text(t, 256, false)?;
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_owned());
        }
    }
    if out.len() > MAX_TAGS {
        return Err(AppError::msg("editTooLong"));
    }
    Ok(out)
}

/// Crea una entrada en `group` y devuelve su identificador.
pub fn add_entry(db: &mut Database, group: &str, input: &EntryInput, scanned: &[Zeroizing<String>]) -> Result<String> {
    let group = target_group(db, group)?;
    // Como KeePassXC, toda entrada nace con los cinco campos estándar.
    let mut base: HashMap<String, Value<String>> = HashMap::new();
    for name in [fields::TITLE, fields::USERNAME, fields::URL, fields::NOTES] {
        base.insert(name.to_owned(), Value::unprotected(String::new()));
    }
    base.insert(fields::PASSWORD.to_owned(), Value::protected(String::new()));
    let new = new_fields(&base, input, scanned)?;
    let tags = clean_tags(input.tags.as_deref().unwrap_or_default())?;

    let mut group = db.group_mut(group).ok_or(AppError::NotFound)?;
    let mut entry = group.add_entry();
    entry.fields = new;
    entry.tags = tags;
    entry.times = Times::new();
    entry.set_icon_builtin(ICON_ENTRY);
    Ok(entry.id().uuid().simple().to_string())
}

/// Modifica una entrada dejando la versión anterior en su historial. Devuelve `false` si no cambiaba nada.
pub fn update_entry(db: &mut Database, entry: &str, input: &EntryInput, scanned: &[Zeroizing<String>]) -> Result<bool> {
    let id: EntryId = parse_entry_id(entry)?;
    let (max_items, max_size) = (db.meta.history_max_items, db.meta.history_max_size);
    let current = db.entry(id).ok_or(AppError::NotFound)?;
    if in_recycle_bin(db, current.parent().id()) {
        return Err(AppError::NotFound);
    }
    let new = new_fields(&current.fields, input, scanned)?;
    let tags = match &input.tags {
        Some(t) => Some(clean_tags(t)?).filter(|t| *t != current.tags),
        None => None,
    };
    if new == current.fields && tags.is_none() {
        return Ok(false);
    }
    let previous = (*current).clone();

    let mut e = db.entry_mut(id).ok_or(AppError::NotFound)?;
    e.fields = new;
    if let Some(tags) = tags {
        e.tags = tags;
    }
    e.times.last_modification = Some(Times::now());
    e.history = Some(push_history(e.history.take(), previous, max_items, max_size));
    Ok(true)
}

/// Devuelve la entrada a como estaba en la versión `index` del historial; la actual pasa antes al historial,
/// así que se puede deshacer. **Los adjuntos no se tocan**: la librería podría borrar datos que el historial
/// todavía usa. Devuelve `false` si no había nada que cambiar.
pub fn restore_version(db: &mut Database, entry: &str, index: usize) -> Result<bool> {
    let id: EntryId = parse_entry_id(entry)?;
    let (max_items, max_size) = (db.meta.history_max_items, db.meta.history_max_size);
    let current = db.entry(id).ok_or(AppError::NotFound)?;
    if in_recycle_bin(db, current.parent().id()) {
        return Err(AppError::NotFound);
    }
    let previous = (*current).clone();
    let history = previous.history.as_ref().map(|h| h.get_entries().as_slice()).unwrap_or_default();
    let old = history.get(index).ok_or(AppError::NotFound)?.clone();
    let icon = current.historical(index).and_then(|e| e.icon().cloned());

    let mut e = db.entry_mut(id).ok_or(AppError::NotFound)?;
    e.fields = old.fields;
    e.tags = old.tags;
    e.autotype = old.autotype;
    e.custom_data = old.custom_data;
    e.foreground_color = old.foreground_color;
    e.background_color = old.background_color;
    e.override_url = old.override_url;
    e.quality_check = old.quality_check;
    e.times.expires = old.times.expires;
    e.times.expiry = old.times.expiry;
    match icon {
        Some(Icon::BuiltIn(n)) => e.set_icon_builtin(n),
        // Si el icono propio ya no existe en el vault, se queda el actual.
        Some(Icon::Custom(c)) => {
            let _ = e.set_icon_custom(c);
        }
        None => e.set_icon_none(),
    }
    if *e == previous {
        return Ok(false);
    }
    e.times.last_modification = Some(Times::now());
    e.history = Some(push_history(e.history.take(), previous, max_items, max_size));
    Ok(true)
}

/// El historial tras añadir `previous`, respetando los límites del vault (negativo = sin límite): se
/// descartan las versiones más antiguas. En el fichero van **de la más antigua a la más reciente**, que es lo
/// que KeePassXC espera al recortar.
fn push_history(old: Option<History>, mut previous: Entry, max_items: Option<isize>, max_size: Option<isize>) -> History {
    previous.history = None;
    let mut versions: Vec<Entry> = old.map(|h| h.get_entries().clone()).unwrap_or_default();
    versions.push(previous);

    let items = max_items.filter(|n| *n >= 0).map_or(usize::MAX, |n| n as usize);
    let size = max_size.filter(|n| *n >= 0).map_or(usize::MAX, |n| n as usize);
    let mut used = 0usize;
    let keep = versions
        .iter()
        .rev()
        .take(items)
        .take_while(|e| {
            used = used.saturating_add(e.fields.iter().map(|(k, v)| k.len() + v.get().len()).sum());
            used <= size
        })
        .count();

    let mut history = History::default();
    // `add_entry` inserta delante: se añaden de la más reciente a la más antigua.
    for version in versions.into_iter().rev().take(keep) {
        history.add_entry(version);
    }
    history
}

// ───────────────────────── Eliminar ─────────────────────────

/// ¿Lo eliminado va a la papelera? Como en KeePassXC, sí salvo que el vault la tenga desactivada.
pub fn uses_recycle_bin(db: &Database) -> bool {
    db.meta.recyclebin_enabled != Some(false)
}

/// La papelera del vault; si aún no existe, se crea como lo haría KeePassXC.
fn recycle_bin(db: &mut Database) -> GroupId {
    if let Some(bin) = db.recycle_bin() {
        return bin.id();
    }
    let id = {
        let mut root = db.root_mut();
        let mut bin = root.add_group();
        bin.name = "Recycle Bin".into();
        bin.set_icon_builtin(ICON_TRASH);
        bin.times = Times::new();
        bin.enable_searching = Some(false);
        bin.enable_autotype = Some(false);
        bin.id()
    };
    db.meta.recyclebin_enabled = Some(true);
    db.meta.recyclebin_uuid = Some(id.uuid());
    db.meta.recyclebin_changed = Some(Times::now());
    id
}

/// Elimina una entrada (a la papelera, o del todo si el vault no la usa). Devuelve el grupo en el que estaba.
pub fn delete_entry(db: &mut Database, entry: &str) -> Result<String> {
    let id = parse_entry_id(entry)?;
    let parent = db.entry(id).ok_or(AppError::NotFound)?.parent().id();
    if in_recycle_bin(db, parent) {
        return Err(AppError::NotFound);
    }
    if uses_recycle_bin(db) {
        let bin = recycle_bin(db);
        let mut e = db.entry_mut(id).ok_or(AppError::NotFound)?;
        e.move_to(bin).map_err(|_| AppError::NotFound)?;
        e.times.location_changed = Some(Times::now());
    } else {
        db.entry_mut(id).ok_or(AppError::NotFound)?.remove();
        // El registro de borrados evita que una sincronización entre copias la resucite.
        db.deleted_objects.insert(id.uuid(), Some(Times::now()));
    }
    Ok(parent.uuid().simple().to_string())
}

/// Elimina una carpeta **vacía**. Devuelve la carpeta que la contenía.
pub fn delete_group(db: &mut Database, group: &str) -> Result<String> {
    let id = target_group(db, group)?;
    let g = db.group(id).ok_or(AppError::NotFound)?;
    let Some(parent) = g.parent().map(|p| p.id()) else { return Err(AppError::msg("editRootFolder")) };
    if g.entries().next().is_some() || g.groups().next().is_some() {
        return Err(AppError::msg("editNotEmpty"));
    }
    if uses_recycle_bin(db) {
        let bin = recycle_bin(db);
        let mut g = db.group_mut(id).ok_or(AppError::NotFound)?;
        g.move_to(bin).map_err(|_| AppError::NotFound)?;
        g.times.location_changed = Some(Times::now());
    } else {
        db.group_mut(id).ok_or(AppError::NotFound)?.remove();
        db.deleted_objects.insert(id.uuid(), Some(Times::now()));
    }
    Ok(parent.uuid().simple().to_string())
}

// ───────────────────────── Papelera ─────────────────────────

/// Algo que está dentro de la papelera (nunca la propia papelera).
enum Trashed {
    Entry(EntryId),
    Group(GroupId),
}

fn trashed(db: &Database, item: &str) -> Result<Trashed> {
    let bin = db.recycle_bin().map(|g| g.id()).ok_or(AppError::NotFound)?;
    let entry = parse_entry_id(item)?;
    if let Some(e) = db.entry(entry) {
        return if in_recycle_bin(db, e.parent().id()) { Ok(Trashed::Entry(entry)) } else { Err(AppError::NotFound) };
    }
    let group = parse_group_id(item)?;
    if group != bin && db.group(group).is_some() && in_recycle_bin(db, group) {
        return Ok(Trashed::Group(group));
    }
    Err(AppError::NotFound)
}

/// Saca algo de la papelera y lo devuelve a la carpeta de la que se eliminó; si ya no existe (o iba dentro de
/// una carpeta eliminada), a la principal. Devuelve la carpeta de destino.
pub fn restore_item(db: &mut Database, item: &str) -> Result<String> {
    let found = trashed(db, item)?;
    let bin = db.recycle_bin().map(|g| g.id()).ok_or(AppError::NotFound)?;
    let root = db.root().id();
    // La carpeta anterior solo vale para lo que se eliminó directamente: en lo anidado sería un dato viejo.
    let previous = match found {
        Trashed::Entry(id) => db.entry(id).filter(|e| e.parent().id() == bin).and_then(|e| e.previous_parent().map(|g| g.id())),
        Trashed::Group(id) => db
            .group(id)
            .filter(|g| g.parent().map(|p| p.id()) == Some(bin))
            .and_then(|g| g.previous_parent().map(|p| p.id())),
    };
    let target = previous.filter(|g| !in_recycle_bin(db, *g)).unwrap_or(root);
    match found {
        Trashed::Entry(id) => {
            let mut e = db.entry_mut(id).ok_or(AppError::NotFound)?;
            e.move_to(target).map_err(|_| AppError::NotFound)?;
            e.times.location_changed = Some(Times::now());
        }
        Trashed::Group(id) => {
            let mut g = db.group_mut(id).ok_or(AppError::NotFound)?;
            g.move_to(target).map_err(|_| AppError::NotFound)?;
            g.times.location_changed = Some(Times::now());
        }
    }
    Ok(target.uuid().simple().to_string())
}

fn purge_entry(db: &mut Database, id: EntryId) {
    if let Some(e) = db.entry_mut(id) {
        e.remove();
        db.deleted_objects.insert(id.uuid(), Some(Times::now()));
    }
}

fn purge_group(db: &mut Database, id: GroupId) {
    // Cada objeto borrado queda registrado, para que una sincronización no lo resucite.
    let mut groups = vec![id];
    let mut entries = Vec::new();
    let mut i = 0;
    while let Some(g) = groups.get(i).and_then(|g| db.group(*g)) {
        entries.extend(g.entries().map(|e| e.id()));
        groups.extend(g.groups().map(|c| c.id()));
        i += 1;
    }
    for e in entries {
        purge_entry(db, e);
    }
    for g in groups.into_iter().rev() {
        if let Some(group) = db.group_mut(g) {
            group.remove();
            db.deleted_objects.insert(g.uuid(), Some(Times::now()));
        }
    }
}

/// Elimina del todo algo que ya estaba en la papelera.
pub fn purge_item(db: &mut Database, item: &str) -> Result<()> {
    match trashed(db, item)? {
        Trashed::Entry(id) => purge_entry(db, id),
        Trashed::Group(id) => purge_group(db, id),
    }
    Ok(())
}

/// Vacía la papelera. Devuelve `false` si ya estaba vacía.
pub fn empty_trash(db: &mut Database) -> bool {
    let Some(bin) = db.recycle_bin() else { return false };
    let entries: Vec<EntryId> = bin.entries().map(|e| e.id()).collect();
    let groups: Vec<GroupId> = bin.groups().map(|g| g.id()).collect();
    let any = !entries.is_empty() || !groups.is_empty();
    for e in entries {
        purge_entry(db, e);
    }
    for g in groups {
        purge_group(db, g);
    }
    any
}

// ───────────────────────── Vault nuevo desde una plantilla ─────────────────────────

const KDBX_MAGIC: [u8; 8] = [0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5];

/// Lee la plantilla comprobando que es un fichero de KeePass.
pub fn read_template(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).map_err(|_| AppError::msg("templateMissing"))?;
    if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
        return Err(AppError::msg("templateInvalid"));
    }
    let data = fs::read(path)?;
    if !data.starts_with(&KDBX_MAGIC) {
        return Err(AppError::msg("templateInvalid"));
    }
    Ok(data)
}

/// Copia la plantilla a `folder/name.kdbx`. **Nunca sobrescribe.** La copia conserva su contraseña.
pub fn create_from_template(template: &Path, folder: &Path, name: &str) -> Result<PathBuf> {
    let name = name.trim();
    let name = match name.len().checked_sub(5) {
        Some(i) if name.get(i..).is_some_and(|x| x.eq_ignore_ascii_case(".kdbx")) => &name[..i],
        _ => name,
    };
    if name.is_empty() || name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        return Err(AppError::msg("templateName"));
    }
    if !folder.is_dir() {
        return Err(AppError::msg("folderMissing"));
    }
    let data = read_template(template)?;
    let target = folder.join(format!("{}.kdbx", crate::attach::safe_file_name(name)));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists { AppError::msg("templateExists") } else { e.into() }
    })?;
    if let Err(e) = file.write_all(&data).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&target);
        return Err(e.into());
    }
    Ok(target)
}

// ───────────────────────── Autocomprobación ─────────────────────────

/// Elemento XML reducido a lo que importa comparar.
#[derive(Default)]
struct Node {
    name: String,
    attrs: Vec<String>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn is_blank(&self) -> bool {
        self.attrs.is_empty() && self.text.is_empty() && self.children.iter().all(Node::is_blank)
    }

    /// Lo que distingue a un elemento de sus hermanos del mismo nombre.
    fn identity(&self) -> (&str, &str) {
        let id = self.children.iter().find(|c| c.name == "UUID" || c.name == "Key" || c.name == "Window");
        (self.name.as_str(), id.map_or("", |c| c.text.as_str()))
    }

    /// El primer dato de `self` que no está en `other` (lo que `other` tenga de más no importa).
    fn missing_in(&self, other: &Node) -> Option<String> {
        if self.text != other.text || self.attrs.iter().any(|a| !other.attrs.contains(a)) {
            return Some(self.name.clone());
        }
        let mut pool: HashMap<(&str, &str), Vec<Option<&Node>>> = HashMap::new();
        for c in &other.children {
            pool.entry(c.identity()).or_default().push(Some(c));
        }
        // Con icono propio, el número de icono estándar no se usa (KeePassXC tampoco lo conserva).
        let custom_icon = self.children.iter().any(|c| c.name == "CustomIconUUID" && !c.is_blank());
        for child in self.children.iter().filter(|c| !c.is_blank() && !(custom_icon && c.name == "IconID")) {
            let Some(candidates) = pool.get_mut(&child.identity()) else { return Some(child.name.clone()) };
            let mut problem = child.name.clone();
            let found = candidates.iter_mut().any(|slot| match slot {
                Some(c) => match child.missing_in(c) {
                    None => {
                        *slot = None;
                        true
                    }
                    Some(p) => {
                        problem = p;
                        false
                    }
                },
                None => false,
            });
            if !found {
                return Some(problem);
            }
        }
        None
    }
}

fn parse_xml(xml: &[u8]) -> Result<Node> {
    let bad = || AppError::msg("vaultCorrupt");
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut stack = vec![Node::default()];
    let mut buf = Vec::new();
    loop {
        let event = reader.read_event_into(&mut buf).map_err(|_| bad())?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let mut node = Node { name: e.name().as_ref().to_owned(), ..Default::default() };
                for a in e.attributes() {
                    let a = a.map_err(|_| bad())?;
                    let value = a.value.into_owned();
                    // Un atributo en «False» equivale a no ponerlo.
                    if !value.eq_ignore_ascii_case("false") {
                        let key = a.key.as_ref().to_owned();
                        node.attrs.push(format!("{key}={}", value.to_ascii_lowercase()));
                    }
                }
                if matches!(event, Event::Empty(_)) {
                    stack.last_mut().ok_or_else(bad)?.children.push(node);
                } else {
                    stack.push(node);
                }
            }
            Event::End(_) => {
                let mut node = stack.pop().ok_or_else(bad)?;
                if !node.children.is_empty() {
                    node.text.clear(); // solo sangrado
                } else if node.attrs.iter().any(|a| a == "Protected=true") {
                    // Cifrado con una clave distinta en cada guardado: los valores se comparan ya descifrados.
                    node.text = "*".into();
                } else if node.name == "Tags" {
                    // KeePassXC separa con `,` y la librería con `;`: ambos valen al leer.
                    node.text = node.text.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(";");
                } else if node.text.eq_ignore_ascii_case("true") || node.text.eq_ignore_ascii_case("false") {
                    node.text.make_ascii_lowercase();
                }
                stack.last_mut().ok_or_else(bad)?.children.push(node);
            }
            Event::Text(t) => stack.last_mut().ok_or_else(bad)?.text.push_str(&t),
            Event::CData(t) => stack.last_mut().ok_or_else(bad)?.text.push_str(&t),
            Event::GeneralRef(r) => {
                let text = &mut stack.last_mut().ok_or_else(bad)?.text;
                match r.resolve_char_ref().map_err(|_| bad())? {
                    Some(c) => text.push(c),
                    None => text.push(match &*r {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(bad()),
                    }),
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let mut root = stack.pop().filter(|_| stack.is_empty()).ok_or_else(bad)?;
    root.text.clear();
    Ok(root)
}

/// Una versión de una entrada comparada dato a dato (sin su historial).
fn same_version(a: &EntryRef, b: &EntryRef) -> bool {
    fn files(e: &EntryRef) -> Vec<(String, Value<Vec<u8>>)> {
        let mut v: Vec<_> = e.attachments_named().map(|(n, a)| (n.to_owned(), a.data.clone())).collect();
        v.sort_by(|x, y| x.0.cmp(&y.0));
        v
    }
    a.fields == b.fields
        && a.autotype == b.autotype
        && a.tags == b.tags
        && a.times == b.times
        && a.custom_data == b.custom_data
        && a.foreground_color == b.foreground_color
        && a.background_color == b.background_color
        && a.override_url == b.override_url
        && a.quality_check == b.quality_check
        && a.icon() == b.icon()
        && a.previous_parent().map(|g| g.id()) == b.previous_parent().map(|g| g.id())
        && files(a) == files(b)
}

fn same_entry(a: &EntryRef, b: &EntryRef) -> bool {
    let versions = |e: &EntryRef| e.history.as_ref().map(|h| h.get_entries().len());
    // La carpeta solo cuenta en la versión actual: el fichero no la guarda en las antiguas.
    a.parent().id() == b.parent().id()
        && same_version(a, b)
        && versions(a) == versions(b)
        && (0..versions(a).unwrap_or(0))
            .all(|i| matches!((a.historical(i), b.historical(i)), (Some(x), Some(y)) if same_version(&x, &y)))
}

/// ¿Tienen las dos bases el mismo contenido? No vale `==`: la librería numera los adjuntos y guarda
/// referencias internas a ellos que cambian al crecer el historial o al borrar, sin que cambie ningún dato.
fn same_content(a: &Database, b: &Database) -> bool {
    a.config == b.config
        && a.meta == b.meta
        && a.deleted_objects == b.deleted_objects
        && a.root().id() == b.root().id()
        && a.num_groups() == b.num_groups()
        && a.num_entries() == b.num_entries()
        && a.num_attachments() == b.num_attachments()
        && a.num_custom_icons() == b.num_custom_icons()
        && a.iter_all_groups().all(|g| b.group(g.id()).is_some_and(|h| *g == *h))
        && a.iter_all_entries().all(|e| b.entry(e.id()).is_some_and(|f| same_entry(&e, &f)))
        && a.iter_all_custom_icons().all(|x| b.custom_icon(x.id()).is_some_and(|y| x.data == y.data))
}

/// Cifra la base a KDBX 4.1 en memoria y comprueba que al reabrirla tiene lo mismo. Devuelve los bytes y la
/// base reabierta, que es exactamente lo que habrá en el fichero.
pub fn serialize(db: &Database, key: &DatabaseKey) -> Result<(Vec<u8>, Database)> {
    let mut db = db.clone();
    db.config.version = DatabaseVersion::KDB4(1);
    let mut out = Vec::new();
    db.save(&mut out, key.clone()).map_err(|_| AppError::msg("editSaveFailed"))?;
    let again = Database::parse(&out, key.clone()).map_err(|_| AppError::msg("editVerify"))?;
    if !same_content(&db, &again) {
        return Err(AppError::msg("editVerify"));
    }
    Ok((out, again))
}

/// ¿Es KDBX 4.0? Al guardarlo pasa a 4.1.
pub fn needs_upgrade(data: &[u8]) -> bool {
    matches!(Database::get_version(&mut &data[..]), Ok(DatabaseVersion::KDB4(0)))
}

/// ¿Se puede reescribir este vault sin perder nada? Guarda en memoria y compara el XML de antes y después.
pub fn check_compatible(data: &[u8], key: &DatabaseKey) -> Result<()> {
    if !matches!(Database::get_version(&mut &data[..]), Ok(DatabaseVersion::KDB4(_))) {
        return Err(AppError::msg("editOldFormat"));
    }
    let failed = || AppError::msg("editVerify");
    // Abrir el original cuesta lo que pida su derivación de clave (a propósito). Las dos lecturas van a la vez.
    let (before, db) = std::thread::scope(|s| {
        let xml = s.spawn(|| Database::get_xml(&mut &data[..], key.clone()));
        let db = Database::parse(data, key.clone());
        (xml.join(), db)
    });
    let before = Zeroizing::new(before.map_err(|_| failed())?.map_err(|_| failed())?);
    let mut db = db.map_err(|_| failed())?;
    // La copia de prueba no sale de la memoria y la derivación de clave no forma parte del contenido: con una
    // trivial, reabrirla es inmediato. Al guardar de verdad se usa la del vault (y se vuelve a verificar).
    db.config.kdf_config = KdfConfig::Aes { rounds: 1 };
    let (saved, _) = serialize(&db, key)?;
    let after = Zeroizing::new(Database::get_xml(&mut &saved[..], key.clone()).map_err(|_| failed())?);
    match parse_xml(&before)?.missing_in(&parse_xml(&after)?) {
        None => Ok(()),
        Some(element) => Err(AppError::msg_arg("editWouldLose", element)),
    }
}

// ───────────────────────── Escritura en disco ─────────────────────────

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// `Cliente.kdbx` → `Cliente.kdbx.bak`: la extensión ya no es `.kdbx` y el escaneo no lo toma por un vault.
pub fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

/// El fichero de bloqueo que deja KeePassXC mientras tiene abierto el vault.
pub fn keepassxc_lock(path: &Path) -> bool {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return false };
    let mut lock = OsString::from(".");
    lock.push(name);
    lock.push(".lock");
    dir.join(lock).exists()
}

/// Un cliente de sincronización o un antivirus puede tener el fichero cogido un instante.
fn retry(mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..5 {
        if f().is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    f()
}

#[cfg(windows)]
fn swap(tmp: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
    use windows::core::PCWSTR;
    if !target.exists() {
        return fs::rename(tmp, target);
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (t, s) = (wide(target), wide(tmp));
    // `ReplaceFileW` conserva los permisos y atributos del original.
    unsafe { ReplaceFileW(PCWSTR(t.as_ptr()), PCWSTR(s.as_ptr()), PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }
        .map_err(|e| std::io::Error::other(e.to_string()))
}

#[cfg(not(windows))]
fn swap(tmp: &Path, target: &Path) -> std::io::Result<()> {
    fs::rename(tmp, target)
}

/// Escribe en un temporal, lo relee y sustituye el destino de una vez. `still_ok` se consulta justo antes.
fn write_atomic(target: &Path, data: &[u8], still_ok: impl Fn() -> Result<()>) -> Result<()> {
    let tmp = with_suffix(target, ".kpm-tmp");
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        if fs::read(&tmp)? != data {
            return Err(AppError::msg("editVerify"));
        }
        still_ok()?;
        retry(|| swap(&tmp, target))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn unchanged(path: &Path, expected: &Fingerprint) -> Result<Vec<u8>> {
    let data = fs::read(path)?;
    if fingerprint(&data) != *expected {
        return Err(AppError::msg("editChanged"));
    }
    Ok(data)
}

/// Sustituye el vault por `data` si sigue siendo el que se abrió (`expected`).
pub fn replace_vault(path: &Path, expected: &Fingerprint, data: &[u8], backup: bool) -> Result<()> {
    let current = unchanged(path, expected)?;
    if fs::metadata(path)?.permissions().readonly() {
        return Err(AppError::msg("editReadOnlyFile"));
    }
    if backup {
        write_atomic(&backup_path(path), &current, || Ok(()))?;
    }
    write_atomic(path, data, || unchanged(path, expected).map(|_| ()))
}

/// Pone el `.bak` en el lugar del vault. El fichero sustituido se conserva como `.damaged`.
pub fn restore_backup(path: &Path, stamp: u64) -> Result<()> {
    let data = fs::read(backup_path(path))?;
    if path.exists() {
        fs::copy(path, with_suffix(path, &format!(".{stamp}.damaged")))?;
    }
    write_atomic(path, &data, || Ok(()))
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EditStatus {
    pub editable: bool,
    /// Código de error que explica por qué no, para que la interfaz lo traduzca.
    pub reason: Option<AppError>,
    /// Es KDBX 4.0: el primer guardado lo sube a 4.1.
    pub upgrade: bool,
    /// Lo que se elimine irá a la papelera (si no, se borra del todo).
    pub recycle_bin: bool,
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
