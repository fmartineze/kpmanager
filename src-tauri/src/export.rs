//! Exporta una carpeta (con todo su contenido, recursivamente) o una entrada suelta a un **nuevo**
//! fichero `.kdbx`, cifrado con una contraseña propia elegida al exportar. El vault de origen nunca
//! se escribe: esto solo lee de él y construye un `Database` nuevo desde cero.

use std::collections::HashMap;

use keepass::DatabaseKey;
use keepass::db::{CustomIconId, Database, EntryMut, EntryRef, GroupId, GroupMut, Icon};
use zeroize::Zeroizing;

use crate::error::{AppError, Result};
use crate::vaultdb::{MAX_ROW_TEXT, clip, parse_entry_id, parse_group_id};

/// Tope de profundidad de subcarpetas: una pila explícita no desborda la pila de llamadas, pero un
/// vault hostil con miles de niveles anidados no debe poder hacer crecer el fichero sin límite.
const MAX_DEPTH: usize = 64;

/// `GroupMut` y `EntryMut` no comparten un trait de iconos (son tipos distintos del mismo crate),
/// así que esto los unifica para no duplicar la lógica de copiar un icono.
trait IconTarget {
    fn set_icon_builtin(&mut self, id: usize);
    fn set_icon_custom(&mut self, id: CustomIconId);
    fn set_icon_custom_new(&mut self, data: Vec<u8>) -> CustomIconId;
}

impl IconTarget for GroupMut<'_> {
    fn set_icon_builtin(&mut self, id: usize) {
        GroupMut::set_icon_builtin(self, id);
    }
    fn set_icon_custom(&mut self, id: CustomIconId) {
        let _ = GroupMut::set_icon_custom(self, id);
    }
    fn set_icon_custom_new(&mut self, data: Vec<u8>) -> CustomIconId {
        GroupMut::set_icon_custom_new(self, data).id()
    }
}

impl IconTarget for EntryMut<'_> {
    fn set_icon_builtin(&mut self, id: usize) {
        EntryMut::set_icon_builtin(self, id);
    }
    fn set_icon_custom(&mut self, id: CustomIconId) {
        let _ = EntryMut::set_icon_custom(self, id);
    }
    fn set_icon_custom_new(&mut self, data: Vec<u8>) -> CustomIconId {
        EntryMut::set_icon_custom_new(self, data).id()
    }
}

/// Copia un icono (estándar o personalizado) de `src_db` a `target`, en la base de destino. Los
/// iconos personalizados se recuerdan en `cache` para no duplicar los bytes por cada entrada/grupo
/// que comparta el mismo icono en el origen.
fn copy_icon<T: IconTarget>(target: &mut T, icon: Option<&Icon>, src_db: &Database, cache: &mut HashMap<CustomIconId, CustomIconId>) {
    match icon {
        Some(Icon::BuiltIn(n)) => target.set_icon_builtin(*n),
        Some(Icon::Custom(cid)) => {
            if let Some(&mapped) = cache.get(cid) {
                target.set_icon_custom(mapped);
            } else if let Some(ci) = src_db.custom_icon(*cid) {
                let new_id = target.set_icon_custom_new(ci.data.clone());
                cache.insert(*cid, new_id);
            }
        }
        None => {}
    }
}

/// Copia una entrada de origen bajo `parent` en `dest`: todos los campos (usuario, contraseña,
/// notas, TOTP, personalizados) con su protección original, etiquetas, icono y adjuntos. No copia
/// el historial: es un vault nuevo e independiente, no una réplica exacta del original.
fn copy_entry(dest: &mut Database, parent: GroupId, src: &EntryRef, cache: &mut HashMap<CustomIconId, CustomIconId>) {
    let icon = src.icon().cloned();
    let src_db = src.database();
    let Some(mut group) = dest.group_mut(parent) else { return };
    let mut e = group.add_entry();
    for (k, v) in &src.fields {
        e.set(k.clone(), v.clone());
    }
    e.tags = src.tags.clone();
    for (name, att) in src.attachments_named() {
        e.add_attachment(name, att.data.clone());
    }
    copy_icon(&mut e, icon.as_ref(), src_db, cache);
}

/// Copia recursivamente (con una pila explícita, no llamadas anidadas) el contenido de `root` del
/// vault de origen bajo `dest_root` en el nuevo. La papelera de reciclaje se omite, igual que en el
/// árbol que ve la interfaz.
fn copy_tree(dest: &mut Database, dest_root: GroupId, src: &Database, root: GroupId) {
    let recycle = src.recycle_bin().map(|g| g.id());
    let mut cache: HashMap<CustomIconId, CustomIconId> = HashMap::new();
    let mut stack: Vec<(GroupId, GroupId, usize)> = vec![(root, dest_root, 0)];
    while let Some((sid, did, depth)) = stack.pop() {
        if Some(sid) == recycle || depth > MAX_DEPTH {
            continue;
        }
        let Some(sgroup) = src.group(sid) else { continue };
        for e in sgroup.entries() {
            copy_entry(dest, did, &e, &mut cache);
        }
        for child in sgroup.groups() {
            let child_id = child.id();
            if Some(child_id) == recycle {
                continue;
            }
            let name = clip(&child.name, MAX_ROW_TEXT);
            let notes = child.notes.clone();
            let icon = child.icon().cloned();
            let Some(new_id) = ({
                let dp = dest.group_mut(did);
                dp.map(|mut dp| {
                    let mut ng = dp.add_group();
                    ng.name = name;
                    ng.notes = notes;
                    ng.id()
                })
            }) else {
                continue;
            };
            if let Some(icon) = &icon
                && let Some(mut ng) = dest.group_mut(new_id)
            {
                copy_icon(&mut ng, Some(icon), src, &mut cache);
            }
            stack.push((child_id, new_id, depth + 1));
        }
    }
}

fn save_new(db: Database, password: &str) -> Result<Vec<u8>> {
    let key = DatabaseKey::new().with_password(password);
    let mut out = Vec::new();
    db.save(&mut out, key).map_err(|_| AppError::msg("exportSaveFailed"))?;
    Ok(out)
}

fn check_password(password: &str) -> Result<()> {
    if password.is_empty() {
        return Err(AppError::msg("exportPasswordEmpty"));
    }
    Ok(())
}

/// Pone a `target`, en `dest`, el icono (estándar o personalizado) que traiga `icon`. Sin icono no hace nada.
fn apply_icon(dest: &mut Database, target: GroupId, icon: &Option<Icon>, src: &Database) {
    let Some(icon) = icon else { return };
    let mut cache = HashMap::new();
    if let Some(mut g) = dest.group_mut(target) {
        copy_icon(&mut g, Some(icon), src, &mut cache);
    }
}

/// Exporta `group_id` (y todo lo que contenga, recursivamente) a los bytes de un `.kdbx` nuevo, cifrado
/// con `password`. La carpeta de nivel superior del fichero exportado se llama como `vault_name`, para
/// saber de qué vault viene el fichero sin tener que abrirlo. Si no se exporta la raíz del vault, la
/// carpeta elegida se conserva como subcarpeta (con su propio nombre e icono) dentro de esa carpeta.
pub fn export_group(src: &Database, group_id: &str, vault_name: &str, password: &Zeroizing<String>) -> Result<Vec<u8>> {
    check_password(password.as_str())?;
    let gid = parse_group_id(group_id)?;
    let group = src.group(gid).ok_or(AppError::NotFound)?;
    let is_root = gid == src.root().id();
    let group_icon = group.icon().cloned();
    let group_name = (!is_root).then(|| clip(&group.name, MAX_ROW_TEXT));

    let mut dest = Database::new();
    let outer_id = {
        let mut root = dest.root_mut();
        let mut g = root.add_group();
        g.name = clip(vault_name, MAX_ROW_TEXT);
        g.id()
    };

    let dest_root = if let Some(name) = group_name {
        let Some(inner_id) = ({
            let dp = dest.group_mut(outer_id);
            dp.map(|mut dp| {
                let mut inner = dp.add_group();
                inner.name = name;
                inner.id()
            })
        }) else {
            return Err(AppError::NotFound);
        };
        apply_icon(&mut dest, inner_id, &group_icon, src);
        inner_id
    } else {
        apply_icon(&mut dest, outer_id, &group_icon, src);
        outer_id
    };

    copy_tree(&mut dest, dest_root, src, gid);
    save_new(dest, password.as_str())
}

/// Exporta una sola entrada, suelta, a los bytes de un `.kdbx` nuevo, dentro de una carpeta llamada
/// como `vault_name` (igual que en `export_group`, para identificar de qué vault viene el fichero).
pub fn export_entry(src: &Database, entry_id: &str, vault_name: &str, password: &Zeroizing<String>) -> Result<Vec<u8>> {
    check_password(password.as_str())?;
    let eid = parse_entry_id(entry_id)?;
    let e = src.entry(eid).ok_or(AppError::NotFound)?;
    let mut dest = Database::new();
    let outer_id = {
        let mut root = dest.root_mut();
        let mut g = root.add_group();
        g.name = clip(vault_name, MAX_ROW_TEXT);
        g.id()
    };
    let mut cache = HashMap::new();
    copy_entry(&mut dest, outer_id, &e, &mut cache);
    save_new(dest, password.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepass::db::{Value, fields};

    const OUT_PW: &str = "exportada-123";

    fn sample() -> Database {
        let mut db = Database::new();
        {
            let mut root = db.root_mut();
            let mut g = root.add_group();
            g.name = "Hosting".into();
            let mut sub = g.add_group();
            sub.name = "Sub".into();
            let mut e = sub.add_entry();
            e.set_unprotected(fields::TITLE, "Panel");
            e.set_unprotected(fields::USERNAME, "admin");
            e.set_protected(fields::PASSWORD, "SECRETO-123");
            e.set_protected("API key", "TOKEN-XYZ");
            e.tags = vec!["web".into()];
            e.add_attachment("nota.txt", Value::protected(b"contenido".to_vec()));
        }
        // Entrada directamente en el grupo de nivel superior, además de la de la subcarpeta.
        {
            let gid = db.root().group_ids().next().unwrap();
            let mut g = db.group_mut(gid).unwrap();
            let mut e = g.add_entry();
            e.set_unprotected(fields::TITLE, "Suelta");
        }
        db
    }

    fn reopen(bytes: Vec<u8>) -> Database {
        Database::parse(&bytes, DatabaseKey::new().with_password(OUT_PW)).unwrap()
    }

    #[test]
    fn export_group_wraps_in_vault_name_and_keeps_structure() {
        let db = sample();
        let gid = db.root().group_ids().next().unwrap().uuid().simple().to_string();
        let bytes = export_group(&db, &gid, "Mi vault", &Zeroizing::new(OUT_PW.into())).unwrap();
        let out = reopen(bytes);

        let root = out.root();
        let wrapper = root.groups().next().unwrap();
        assert_eq!(wrapper.name, "Mi vault");
        assert_eq!(root.groups().count(), 1);
        let hosting = wrapper.groups().find(|g| g.name == "Hosting").unwrap();
        assert!(hosting.entries().any(|e| e.get_title() == Some("Suelta")));
        let sub = hosting.groups().find(|g| g.name == "Sub").unwrap();
        let panel = sub.entries().find(|e| e.get_title() == Some("Panel")).unwrap();
        assert_eq!(panel.get_password(), Some("SECRETO-123"));
        assert_eq!(panel.get(fields::USERNAME), Some("admin"));
        assert_eq!(panel.get("API key"), Some("TOKEN-XYZ"));
        assert_eq!(panel.tags, vec!["web".to_string()]);
        assert_eq!(panel.attachment_by_name("nota.txt").unwrap().data.get().as_slice(), b"contenido");
    }

    #[test]
    fn export_group_at_vault_root_does_not_double_nest() {
        let db = sample();
        let root_id = db.root().id().uuid().simple().to_string();
        let bytes = export_group(&db, &root_id, "Mi vault", &Zeroizing::new(OUT_PW.into())).unwrap();
        let out = reopen(bytes);

        let root = out.root();
        assert_eq!(root.groups().count(), 1);
        let wrapper = root.groups().next().unwrap();
        assert_eq!(wrapper.name, "Mi vault");
        assert!(wrapper.groups().any(|g| g.name == "Hosting"));
    }

    #[test]
    fn export_entry_is_wrapped_in_vault_name() {
        let db = sample();
        let eid = db
            .root()
            .group_by_path(&["Hosting", "Sub"])
            .unwrap()
            .entry_by_name("Panel")
            .unwrap()
            .id()
            .uuid()
            .simple()
            .to_string();
        let bytes = export_entry(&db, &eid, "Mi vault", &Zeroizing::new(OUT_PW.into())).unwrap();
        let out = reopen(bytes);
        let root = out.root();
        assert_eq!(root.groups().count(), 1);
        let wrapper = root.groups().next().unwrap();
        assert_eq!(wrapper.name, "Mi vault");
        assert_eq!(wrapper.groups().count(), 0);
        let e = wrapper.entries().next().unwrap();
        assert_eq!(e.get_title(), Some("Panel"));
        assert_eq!(e.get_password(), Some("SECRETO-123"));
    }

    #[test]
    fn empty_password_is_rejected() {
        let db = sample();
        let gid = db.root().group_ids().next().unwrap().uuid().simple().to_string();
        assert!(matches!(
            export_group(&db, &gid, "Mi vault", &Zeroizing::new(String::new())),
            Err(AppError::Msg { code: "exportPasswordEmpty", .. })
        ));
    }

    #[test]
    fn unknown_ids_are_not_found() {
        let db = sample();
        let bad = uuid::Uuid::new_v4().simple().to_string();
        assert!(export_group(&db, &bad, "Mi vault", &Zeroizing::new(OUT_PW.into())).is_err());
        assert!(export_entry(&db, &bad, "Mi vault", &Zeroizing::new(OUT_PW.into())).is_err());
    }
}
