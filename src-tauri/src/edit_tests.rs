use super::*;
use crate::model::Vault;
use crate::vaultdb::{self, Session};

const PW: &str = "pw";

/// Copia a un directorio temporal uno de los vaults creados con KeePassXC (`tests/fixtures`).
fn fixture(dir: &Path, name: &str, keyfile: bool) -> Vault {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let path = dir.join("Cliente.kdbx");
    fs::copy(source.join(name), &path).unwrap();
    Vault {
        id: "1".into(),
        client: "c".into(),
        path,
        password: Some(Zeroizing::new(PW.into())),
        keyfile: keyfile.then(|| source.join("clave.keyx")),
        ..Default::default()
    }
}

const ALL: [(&str, bool); 3] =
    [("keepassxc-completo.kdbx", false), ("keepassxc-basico.kdbx", false), ("keepassxc-clave.kdbx", true)];

fn root(db: &Database) -> String {
    db.root().id().uuid().simple().to_string()
}

fn input(title: &str, password: &str) -> EntryInput {
    EntryInput { title: Some(title.into()), password: Some(password.into()), ..Default::default() }
}

/// Abre, cambia y guarda como lo hace la app.
fn save(vault: &Vault, backup: bool, change: impl FnOnce(&mut Database)) -> Database {
    let (mut db, file) = vaultdb::open_full(vault).unwrap();
    change(&mut db);
    let (_, key) = vaultdb::read(vault).unwrap();
    let (bytes, _) = serialize(&db, &key).unwrap();
    replace_vault(&vault.path, &file, &bytes, backup).unwrap();
    vaultdb::open(vault).unwrap()
}

fn find(db: &Database, title: &str) -> String {
    let root = db.root();
    let direct = root.entry_by_name(title).map(|e| e.id());
    let nested = || root.groups().find_map(|g| g.entry_by_name(title).map(|e| e.id()));
    let id = direct.or_else(nested).unwrap();
    id.uuid().simple().to_string()
}

#[test]
fn keepassxc_vaults_are_compatible_and_editable() {
    for (name, keyfile) in ALL {
        let dir = tempfile::tempdir().unwrap();
        let vault = fixture(dir.path(), name, keyfile);
        let (data, key) = vaultdb::read(&vault).unwrap();
        check_compatible(&data, &key).unwrap_or_else(|e| panic!("{name}: {e}"));

        let db = save(&vault, true, |db| {
            let top = root(db);
            let folder = add_group(db, &top, "Nueva carpeta").unwrap();
            add_entry(db, &folder, &input("Creada", "secreta ñ <&>"), &[]).unwrap();
        });
        let top = db.root();
        let folder = top.group_by_name("Nueva carpeta").expect(name);
        let entry = folder.entry_by_name("Creada").unwrap();
        assert_eq!(entry.get_password(), Some("secreta ñ <&>"));
        assert!(entry.fields[fields::PASSWORD].is_protected());
        assert!(entry.times.creation.is_some() && folder.times.creation.is_some());
        assert!(!needs_upgrade(&fs::read(&vault.path).unwrap()), "queda en 4.1");
        // Y sigue siendo compatible después de haberlo guardado nosotros.
        let (data, key) = vaultdb::read(&vault).unwrap();
        check_compatible(&data, &key).unwrap();
    }
}

#[test]
fn update_keeps_history_and_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-completo.kdbx", false);
    let before = vaultdb::open(&vault).unwrap();
    let id = find(&before, "Panel");
    let old = (*before.entry(parse_entry_id(&id).unwrap()).unwrap()).clone();
    let history = old.history.as_ref().unwrap().get_entries().len();

    let db = save(&vault, true, |db| {
        let change = EntryInput { username: Some("nuevo".into()), ..Default::default() };
        assert!(update_entry(db, &id, &change, &[]).unwrap());
    });
    let entry = db.entry(parse_entry_id(&id).unwrap()).unwrap();
    assert_eq!(entry.get_username(), Some("nuevo"));
    assert_eq!(entry.get_password(), old.get_password());
    assert_eq!(entry.tags, old.tags);
    assert_eq!(entry.autotype, old.autotype);
    assert_eq!(entry.custom_data, old.custom_data);
    assert_eq!(entry.attachment_by_name("nota.txt").unwrap().data.get().as_slice(), b"contenido");
    let versions = entry.history.as_ref().unwrap().get_entries();
    assert_eq!(versions.len(), history + 1);
    assert_eq!(versions.last().unwrap().fields, old.fields, "la anterior va al final");
    assert_eq!(db.meta, before.meta);
    assert_eq!(db.deleted_objects, before.deleted_objects);
}

#[test]
fn saving_nothing_new_is_not_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-completo.kdbx", false);
    let mut db = vaultdb::open(&vault).unwrap();
    let id = find(&db, "Panel");
    let form = db.entry(parse_entry_id(&id).unwrap()).unwrap();
    let same = EntryInput {
        title: form.get_title().map(str::to_owned),
        tags: Some(form.tags.clone()),
        custom: Some(
            form.fields
                .keys()
                .filter(|k| is_custom_field(k))
                .map(|k| CustomInput {
                    name: k.clone(),
                    original: Some(k.clone()),
                    value: None,
                    protected: form.fields[k].is_protected(),
                })
                .collect(),
        ),
        ..Default::default()
    };
    assert!(!update_entry(&mut db, &id, &same, &[]).unwrap());
}

#[test]
fn custom_fields_and_totp() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-basico.kdbx", false);
    let mut db = vaultdb::open(&vault).unwrap();
    let id = find(&db, "Correo");
    let custom = |name: &str, original: Option<&str>, value: Option<&str>, protected| CustomInput {
        name: name.into(),
        original: original.map(Into::into),
        value: value.map(Into::into),
        protected,
    };
    let get = |db: &Database, name: &str| {
        db.entry(parse_entry_id(&id).unwrap()).unwrap().fields.get(name).map(|v| (v.get().clone(), v.is_protected()))
    };

    let change = EntryInput {
        custom: Some(vec![custom("Token", None, Some("abc"), true), custom("SSH-PORT", None, Some("2222"), false)]),
        totp: TotpInput::Manual { secret: "jbsw y3dp ehpk 3pxp".into() },
        ..Default::default()
    };
    assert!(update_entry(&mut db, &id, &change, &[]).unwrap());
    assert_eq!(get(&db, "Token"), Some(("abc".into(), true)));
    assert!(get(&db, "otp").unwrap().1, "la semilla va protegida");
    assert_eq!(vaultdb::secret(&db, &id, "totp").unwrap().len(), 6);

    // Renombrar un campo protegido sin verlo conserva su valor; los que no se envían se quitan.
    let change = EntryInput {
        custom: Some(vec![custom("API", Some("Token"), None, true)]),
        totp: TotpInput::Remove,
        ..Default::default()
    };
    assert!(update_entry(&mut db, &id, &change, &[]).unwrap());
    assert_eq!(get(&db, "API"), Some(("abc".into(), true)));
    assert_eq!((get(&db, "Token"), get(&db, "SSH-PORT"), get(&db, "otp")), (None, None, None));

    let scanned = [Zeroizing::new("otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ".to_owned())];
    let change = EntryInput { totp: TotpInput::Scanned { index: 0 }, ..Default::default() };
    assert!(update_entry(&mut db, &id, &change, &scanned).unwrap());
    assert_eq!(get(&db, "otp").unwrap().0, format!("{}&digits=6", scanned[0].as_str()));
    assert_eq!(vaultdb::secret(&db, &id, "totp").unwrap().len(), 6);

    for bad in [
        EntryInput { custom: Some(vec![custom("Password", None, Some("x"), false)]), ..Default::default() },
        EntryInput { custom: Some(vec![custom("a", None, None, false), custom("a", None, None, false)]), ..Default::default() },
        EntryInput { custom: Some(vec![custom(" ", None, None, false)]), ..Default::default() },
        EntryInput { title: Some("con\u{1}control".into()), ..Default::default() },
        EntryInput { totp: TotpInput::Manual { secret: "no-base32!".into() }, ..Default::default() },
        EntryInput { totp: TotpInput::Manual { secret: "otpauth://totp/a?secret=JBSWY3DP&period=0".into() }, ..Default::default() },
        EntryInput { totp: TotpInput::Scanned { index: 5 }, ..Default::default() },
    ] {
        assert!(update_entry(&mut db, &id, &bad, &scanned).is_err());
    }
}

#[test]
fn history_respects_the_vault_limits() {
    let mut db = Database::new();
    db.meta.history_max_items = Some(2);
    let top = root(&db);
    let id = add_entry(&mut db, &top, &input("v0", "p"), &[]).unwrap();
    for title in ["v1", "v2", "v3"] {
        update_entry(&mut db, &id, &input(title, "p"), &[]).unwrap();
    }
    let titles = |db: &Database| -> Vec<String> {
        db.entry(parse_entry_id(&id).unwrap())
            .unwrap()
            .history
            .as_ref()
            .unwrap()
            .get_entries()
            .iter()
            .map(|e| e.get_title().unwrap().to_owned())
            .collect()
    };
    assert_eq!(titles(&db), ["v1", "v2"], "de la más antigua a la más reciente");
    db.meta.history_max_size = Some(0);
    update_entry(&mut db, &id, &input("v4", "p"), &[]).unwrap();
    assert!(titles(&db).is_empty());
}

#[test]
fn nothing_is_added_to_the_recycle_bin_and_names_are_required() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = vaultdb::open(&fixture(dir.path(), "keepassxc-completo.kdbx", false)).unwrap();
    let bin = db.recycle_bin().unwrap().id().uuid().simple().to_string();
    assert!(add_group(&mut db, &bin, "x").is_err());
    assert!(add_entry(&mut db, &bin, &input("x", "y"), &[]).is_err());
    let top = root(&db);
    assert!(add_group(&mut db, &top, "  ").is_err());
}

#[test]
fn backup_holds_the_previous_version_and_is_not_scanned_as_a_vault() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-basico.kdbx", false);
    let original = fs::read(&vault.path).unwrap();
    let change = |name: &'static str| {
        move |db: &mut Database| {
            let top = root(db);
            add_group(db, &top, name).unwrap();
        }
    };
    save(&vault, true, change("uno"));
    assert_eq!(fs::read(backup_path(&vault.path)).unwrap(), original);
    // Segundo guardado de la misma apertura: el `.bak` no se toca.
    save(&vault, false, change("dos"));
    assert_eq!(fs::read(backup_path(&vault.path)).unwrap(), original);
    assert_eq!(crate::scan::scan_dir(dir.path(), &Default::default()).len(), 1);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "no quedan temporales");

    fs::write(&vault.path, b"roto").unwrap();
    restore_backup(&vault.path, 1).unwrap();
    assert_eq!(fs::read(&vault.path).unwrap(), original);
    assert_eq!(fs::read(dir.path().join("Cliente.kdbx.1.damaged")).unwrap(), b"roto");
}

#[test]
fn a_file_changed_elsewhere_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-basico.kdbx", false);
    let (_, file) = vaultdb::open_full(&vault).unwrap();
    fs::write(&vault.path, b"cambio de otro equipo").unwrap();
    let err = replace_vault(&vault.path, &file, b"mio", true).unwrap_err();
    assert!(matches!(err, AppError::Msg { code: "editChanged", .. }));
    assert_eq!(fs::read(&vault.path).unwrap(), b"cambio de otro equipo");
    assert!(!backup_path(&vault.path).exists());
}

#[test]
fn keepassxc_lock_file_is_detected() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("Cliente.kdbx");
    assert!(!keepassxc_lock(&vault));
    fs::write(dir.path().join(".Cliente.kdbx.lock"), b"").unwrap();
    assert!(keepassxc_lock(&vault));
}

#[test]
fn a_vault_that_would_lose_data_stays_read_only() {
    let parse = |x: &str| parse_xml(x.as_bytes()).unwrap();
    let a = parse("<F><Entry><UUID>1</UUID><Raro>dato</Raro></Entry></F>");
    assert_eq!(a.missing_in(&parse("<F><Entry><UUID>1</UUID></Entry></F>")).as_deref(), Some("Raro"));
    // Un dato que pasa de una entrada a otra también es una pérdida.
    let a = parse("<F><E><UUID>1</UUID><V>a</V></E><E><UUID>2</UUID><V>b</V></E></F>");
    let b = parse("<F><E><UUID>1</UUID><V>b</V></E><E><UUID>2</UUID><V>a</V></E></F>");
    assert!(a.missing_in(&b).is_some());
    // El orden, los elementos vacíos y lo que se añada no cuentan.
    let a = parse("<F><E><UUID>1</UUID><X/><B>True</B><T>a&amp;b</T></E></F>");
    let b = parse("<F>\n <E><T>a&#38;b</T><B>true</B><UUID>1</UUID><Nuevo>n</Nuevo></E>\n</F>");
    assert_eq!(a.missing_in(&b), None);

    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-basico.kdbx", false);
    let (mut data, key) = vaultdb::read(&vault).unwrap();
    data[8] = 1; // versión menor / mayor: 3.1
    data[10] = 3;
    assert!(matches!(check_compatible(&data, &key), Err(AppError::Msg { code: "editOldFormat", .. })));
}

#[test]
fn session_only_allows_saving_a_checked_vault() {
    let s = Session::default();
    s.set("1".into(), Database::new(), [0; 32]);
    assert!(matches!(s.snapshot("1"), Err(AppError::Msg { code: "editReadOnly", .. })));
    s.set_editable("1", true).unwrap();
    assert!(s.snapshot("1").is_ok());
    assert!(s.snapshot("2").is_err());
}

#[test]
fn old_format_vaults_stay_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-3.1.kdbx", false);
    let (data, key) = vaultdb::read(&vault).unwrap();
    assert!(matches!(check_compatible(&data, &key), Err(AppError::Msg { code: "editOldFormat", .. })));
}

/// Necesita KeePassXC instalado: `cargo test -- --ignored keepassxc_reads`.
#[test]
#[ignore]
fn keepassxc_reads_what_we_save() {
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-completo.kdbx", false);
    let id = find(&vaultdb::open(&vault).unwrap(), "Panel");
    for (n, user) in ["primero", "segundo"].into_iter().enumerate() {
        save(&vault, n == 0, |db| {
            let change = EntryInput {
                username: Some(user.into()),
                totp: TotpInput::Manual { secret: "JBSWY3DPEHPK3PXP".into() },
                ..Default::default()
            };
            update_entry(db, &id, &change, &[]).unwrap();
            if n == 0 {
                let top = root(db);
                let folder = add_group(db, &top, "Carpeta KP").unwrap();
                add_entry(db, &folder, &input("Creada", "clave-nueva"), &[]).unwrap();
            }
        });
    }
    let run = |args: &[&str]| {
        let mut child = Command::new(r"C:\Program Files\KeePassXC\keepassxc-cli.exe")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"pw\n").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let path = vault.path.to_str().unwrap();
    let xml = run(&["export", "-f", "xml", path]);
    assert!(xml.contains("Carpeta KP") && xml.contains("clave-nueva"));
    // Historial de «Panel»: la versión más reciente («primero») queda la última.
    let history = &xml[xml.find("<History>").unwrap()..xml.find("</History>").unwrap()];
    assert!(history.rfind("admin").unwrap() < history.rfind("primero").unwrap());
    assert!(!history.contains("segundo"));
    let shown = run(&["show", "-t", path, "Sub/Panel"]);
    assert_eq!(shown.trim().len(), 6, "KeePassXC calcula el TOTP");
}

#[test]
fn an_existing_code_without_digits_shows_six_and_a_zero_period_does_not_crash() {
    let mut db = Database::new();
    let top = root(&db);
    let id = add_entry(&mut db, &top, &input("x", "y"), &[]).unwrap();
    let entry = parse_entry_id(&id).unwrap();
    let set = |db: &mut Database, uri: &str| {
        db.entry_mut(entry).unwrap().fields.insert(fields::OTP.into(), Value::protected(uri.to_owned()));
    };
    set(&mut db, "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP");
    assert_eq!(vaultdb::secret(&db, &id, "totp").unwrap().len(), 6);
    set(&mut db, "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&period=0");
    assert!(vaultdb::secret(&db, &id, "totp").is_err());
}

#[test]
fn history_can_be_read_and_restored_without_losing_attachments() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-completo.kdbx", false);
    let id = find(&vaultdb::open(&vault).unwrap(), "Panel");
    let entry = parse_entry_id(&id).unwrap();
    let original = (*vaultdb::open(&vault).unwrap().entry(entry).unwrap()).clone();

    let db = save(&vault, true, |db| {
        let change = EntryInput {
            username: Some("otro".into()),
            password: Some("nueva".into()),
            tags: Some(vec!["z".into()]),
            ..Default::default()
        };
        update_entry(db, &id, &change, &[]).unwrap();
    });
    let json = serde_json::to_value(vaultdb::history(&db, &id).unwrap()).unwrap();
    let latest = &json[0];
    assert_eq!(latest["username"], "admin");
    assert_eq!(latest["changed"], serde_json::json!(["username", "password", "tags"]));
    assert!(!json.to_string().contains("sec&ret"), "sin contraseñas");
    let index = latest["index"].as_u64().unwrap() as usize;
    let old_password = vaultdb::version_secret(&db, &id, index, "password").unwrap();
    assert_eq!(old_password.as_str(), original.get_password().unwrap());

    let db = save(&vault, false, |db| assert!(restore_version(db, &id, index).unwrap()));
    let restored = db.entry(entry).unwrap();
    assert_eq!(restored.fields, original.fields);
    assert_eq!(restored.tags, original.tags);
    assert_eq!(restored.attachment_by_name("nota.txt").unwrap().data.get().as_slice(), b"contenido");
    // Lo que había antes de restaurar queda en el historial, así que se puede deshacer.
    let json = serde_json::to_value(vaultdb::history(&db, &id).unwrap()).unwrap();
    assert_eq!(json[0]["username"], "otro");
    assert_eq!(json[0]["attachments"], serde_json::json!(["nota.txt"]));

    let mut db = db;
    let same = vaultdb::history(&db, &id).unwrap().len();
    assert!(restore_version(&mut db, &id, 999).is_err());
    assert_eq!(vaultdb::history(&db, &id).unwrap().len(), same);
}

#[test]
fn deleting_goes_to_the_recycle_bin_or_removes_for_good() {
    for enabled in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let vault = fixture(dir.path(), "keepassxc-completo.kdbx", false);
        // Una segunda entrada con adjunto, para comprobar que borrar la primera no lo descoloca.
        save(&vault, true, |db| {
            db.meta.recyclebin_enabled = Some(enabled);
            let top = root(db);
            let other = add_entry(db, &top, &input("Otra", "p"), &[]).unwrap();
            db.entry_mut(parse_entry_id(&other).unwrap()).unwrap().add_attachment("b.txt", Value::protected(b"segundo".to_vec()));
        });
        let id = find(&vaultdb::open(&vault).unwrap(), "Panel");
        let entry = parse_entry_id(&id).unwrap();
        let db = save(&vault, false, |db| {
            delete_entry(db, &id).unwrap();
        });
        let other = db.entry(parse_entry_id(&find(&db, "Otra")).unwrap()).unwrap();
        assert_eq!(other.attachment_by_name("b.txt").unwrap().data.get().as_slice(), b"segundo");
        match db.entry(entry) {
            Some(e) => {
                assert!(enabled);
                assert_eq!(e.parent().id(), db.recycle_bin().unwrap().id());
                assert_eq!(e.attachment_by_name("nota.txt").unwrap().data.get().as_slice(), b"contenido");
            }
            None => {
                assert!(!enabled);
                assert!(db.deleted_objects.contains_key(&entry.uuid()));
            }
        }
    }
}

#[test]
fn only_empty_folders_can_be_deleted() {
    for enabled in [true, false] {
        let mut db = Database::new();
        db.meta.recyclebin_enabled = Some(enabled);
        let top = root(&db);
        let a = add_group(&mut db, &top, "A").unwrap();
        let b = add_group(&mut db, &a, "B").unwrap();
        let entry = add_entry(&mut db, &b, &input("x", "y"), &[]).unwrap();
        let code = |r: Result<String>| match r {
            Err(AppError::Msg { code, .. }) => code,
            other => panic!("{other:?}"),
        };
        assert_eq!(code(delete_group(&mut db, &a)), "editNotEmpty");
        assert_eq!(code(delete_group(&mut db, &b)), "editNotEmpty");
        assert_eq!(code(delete_group(&mut db, &top)), "editRootFolder");
        assert_eq!(delete_entry(&mut db, &entry).unwrap(), b);
        assert_eq!(delete_group(&mut db, &b).unwrap(), a);
        assert_eq!(delete_group(&mut db, &a).unwrap(), top);
        assert_eq!(db.num_groups(), if enabled { 4 } else { 1 });
        // Lo que ya está en la papelera no se vuelve a tocar desde aquí.
        if enabled {
            assert!(delete_entry(&mut db, &entry).is_err());
            assert!(delete_group(&mut db, &a).is_err());
        }
        serialize(&db, &DatabaseKey::new().with_password(PW)).unwrap();
    }
}

#[test]
fn a_template_is_copied_without_ever_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let template = fixture(dir.path(), "keepassxc-basico.kdbx", false).path;
    let folder = dir.path().join("clientes");
    fs::create_dir(&folder).unwrap();
    let made = create_from_template(&template, &folder, " Acme S.L. ").unwrap();
    assert_eq!(made, folder.join("Acme S.L.kdbx"));
    assert_eq!(fs::read(&made).unwrap(), fs::read(&template).unwrap());
    let code = |r: Result<PathBuf>| match r {
        Err(AppError::Msg { code, .. }) => code,
        other => panic!("{other:?}"),
    };
    fs::write(&made, b"ya usado").unwrap();
    assert_eq!(code(create_from_template(&template, &folder, "Acme S.L.kdbx")), "templateExists");
    assert_eq!(fs::read(&made).unwrap(), b"ya usado");
    for bad in ["", "  ", "a/b", "..\\fuera", "x:y"] {
        assert_eq!(code(create_from_template(&template, &folder, bad)), "templateName", "{bad}");
    }
    assert_eq!(code(create_from_template(&template, &dir.path().join("no"), "a")), "folderMissing");
    assert_eq!(code(create_from_template(&made, &folder, "b")), "templateInvalid");
}

#[test]
fn the_recycle_bin_restores_to_where_things_were_and_purges_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let vault = fixture(dir.path(), "keepassxc-completo.kdbx", false);
    let mut ids = (String::new(), String::new(), String::new());
    save(&vault, true, |db| {
        let top = root(db);
        let a = add_group(db, &top, "A").unwrap();
        let b = add_group(db, &a, "B").unwrap();
        let x = add_entry(db, &a, &input("x", "clave-x"), &[]).unwrap();
        ids = (a, b, x);
    });
    let (a, b, x) = ids;
    let panel = find(&vaultdb::open(&vault).unwrap(), "Panel");
    let parent_of = |db: &Database, id: &str| db.entry(parse_entry_id(id).unwrap()).unwrap().parent().id().uuid().simple().to_string();

    // Entrada: vuelve a su carpeta, también después de guardar y releer el fichero.
    save(&vault, false, |db| {
        delete_entry(db, &x).unwrap();
    });
    let db = save(&vault, false, |db| {
        assert_eq!(restore_item(db, &x).unwrap(), a);
    });
    assert_eq!(parent_of(&db, &x), a);

    // Carpeta: B vuelve dentro de A.
    let db = save(&vault, false, |db| {
        delete_group(db, &b).unwrap();
        assert_eq!(restore_item(db, &b).unwrap(), a);
    });
    assert!(restore_item(&mut db.clone(), &b).is_err(), "ya no está en la papelera");

    // Si su carpeta también se eliminó, va a la principal.
    save(&vault, false, |db| {
        delete_entry(db, &x).unwrap();
        delete_group(db, &b).unwrap();
        delete_group(db, &a).unwrap();
        let top = root(db);
        assert_eq!(restore_item(db, &x).unwrap(), top);
    });

    // Borrado definitivo de algo suelto y vaciado, con lo que tiene historial y adjuntos.
    let db = save(&vault, false, |db| {
        assert!(purge_item(db, &x).is_err(), "solo desde la papelera");
        delete_entry(db, &x).unwrap();
        delete_entry(db, &panel).unwrap();
        purge_item(db, &x).unwrap();
        assert!(empty_trash(db));
        assert!(!empty_trash(db));
    });
    for id in [&x, &panel] {
        assert!(db.entry(parse_entry_id(id).unwrap()).is_none());
        assert!(db.deleted_objects.contains_key(&parse_entry_id(id).unwrap().uuid()));
    }
    assert_eq!(db.num_attachments(), 0);
    let bin = db.recycle_bin().unwrap();
    assert!(purge_item(&mut db.clone(), &bin.id().uuid().simple().to_string()).is_err());
}
