import { invoke } from "@tauri-apps/api/core";
import { errorText, type Lang, type LangPref } from "./i18n";
import type { ThemePref } from "./theme";

export interface Vault {
  id: string;
  client: string;
  path: string;
  keyfile: string | null;
  hasPassword: boolean;
  favorite: boolean;
  lastOpened: number | null;
  tags: string[];
  /** Abrir siempre directamente en KeePassXC, sin la vista dentro de la app. */
  openExternal: boolean;
}

export interface VaultInput {
  client: string;
  path: string;
  keyfile: string | null;
  password: string | null;
  clearPassword: boolean;
  tags: string[];
  openExternal: boolean;
}

export interface Candidate {
  client: string;
  path: string;
  already: boolean;
  ignored: boolean;
}

export interface Status {
  exists: boolean;
  unlocked: boolean;
}

export interface Prefs {
  shortcut: string | null;
  minimizeToTray: boolean;
  closeToTray: boolean;
  lockOnHide: boolean;
  sortByName: boolean;
  theme: ThemePref;
  language: LangPref;
  checkUpdates: boolean;
  /** Versión de la que el usuario pidió no volver a recibir avisos. */
  ignoredUpdate: string | null;
  /** Segundos hasta vaciar el portapapeles tras copiar un secreto (0 = no vaciarlo). */
  clipboardClearSecs: number;
  /** Minutos sin actividad hasta cerrar el vault abierto (0 = nunca). */
  vaultIdleMinutes: number;
  hideFromCapture: boolean;
  showVaultIcons: boolean;
  /** Cliente de las conexiones SSH. */
  sshClient: "console" | "putty";
  /** Ruta de putty.exe; la fija Rust tras elegirla en un cuadro nativo. */
  puttyPath: string | null;
}

/** Lo que se edita desde Ajustes (el atajo y la versión ignorada tienen sus propios comandos). */
export type PrefsUpdate = Omit<Prefs, "shortcut" | "ignoredUpdate" | "puttyPath">;

export type IconView = { kind: "std"; id: number } | { kind: "custom"; id: string };

export interface GroupNode {
  id: string;
  parent: string | null;
  name: string;
  icon: IconView | null;
}

export interface EntryRow {
  id: string;
  group: string;
  title: string;
  username: string;
  url: string;
  icon: IconView | null;
  tags: string[];
  hasTotp: boolean;
  hasAttachments: boolean;
}

/** El árbol del vault: nunca lleva contraseñas, notas ni semillas TOTP. */
export interface VaultTree {
  /** Cuántas entradas y carpetas hay en la papelera. */
  trash?: number;
  root: string;
  groups: GroupNode[];
  entries: EntryRow[];
  /** Iconos personalizados ya validados, como `data:image/png;base64,…`. */
  icons: Record<string, string>;
}

export interface FieldInfo {
  name: string;
  protected: boolean;
  value: string | null;
}

export interface EntryDetail {
  id: string;
  title: string;
  username: string;
  url: string;
  notes: string;
  tags: string[];
  hasPassword: boolean;
  hasTotp: boolean;
  fields: FieldInfo[];
  attachments: { name: string; size: number }[];
  historyCount: number;
}

/** Una versión anterior de una entrada, sin secretos. */
export interface EntryVersion {
  index: number;
  modified: number | null;
  /** Qué cambió con la edición siguiente: `password`, `username`…, `custom:<nombre>`. */
  changed: string[];
  /** Qué es distinto de la versión actual. */
  differs: string[];
  title: string;
  username: string;
  url: string;
  notes: string;
  tags: string[];
  fields: FieldInfo[];
  hasPassword: boolean;
  hasTotp: boolean;
  attachments: string[];
}

export interface Totp {
  code: string;
  validFor: number;
  period: number;
}

export interface EditStatus {
  editable: boolean;
  /** Error del backend que explica por qué es de solo lectura. */
  reason: unknown | null;
  upgrade: boolean;
  /** Lo eliminado irá a la papelera del vault. */
  recycleBin?: boolean;
}

export type Identity = { kind: "password"; password: string } | { kind: "hello" };

/** Entrada completa para el formulario, sin los valores protegidos. */
export interface EntryForm {
  title: string;
  username: string;
  url: string;
  notes: string;
  tags: string[];
  fields: FieldInfo[];
  hasPassword: boolean;
  hasTotp: boolean;
}

export type TotpInput =
  | { kind: "keep" }
  | { kind: "remove" }
  | { kind: "manual"; secret: string }
  | { kind: "scanned"; index: number };

/** En cada campo, `null` = no tocar. */
export interface EntryInput {
  title: string | null;
  username: string | null;
  password: string | null;
  url: string | null;
  notes: string | null;
  tags: string[] | null;
  custom: { name: string; original: string | null; value: string | null; protected: boolean }[] | null;
  totp: TotpInput;
}

export interface Saved {
  tree: VaultTree;
  id: string;
}

export interface ScannedOtp {
  issuer: string;
  account: string;
  code: string;
}

export type ImportMode = "merge" | "replace";

export interface ImportSummary {
  vaults: number;
  folders: number;
  replaced: boolean;
}

export interface HelloStatus {
  supported: boolean;
  enabled: boolean;
}

export interface DataLocation {
  path: string;
  isDefault: boolean;
  exists: boolean;
}

export type DataAction = "folder" | "existing" | "default";

export interface Settings {
  keepassxcPath: string | null;
  defaultKeyfile: string | null;
  /** `.kdbx` que se copia para crear vaults nuevos. */
  template: string | null;
}

export interface WatchedFolder {
  path: string;
  reachable: boolean;
  vaults: number;
}

export interface WatchedView {
  folders: WatchedFolder[];
  ignoredCount: number;
}

/** Vault que ya no está en su ruta pero sí en otra (carpeta renombrada o movida). */
export interface MovedVault {
  id: string;
  client: string;
  from: string;
  to: string;
  /** Se abre con la contraseña y el fichero de clave guardados: es el mismo vault. */
  verified: boolean;
}

export interface SyncReport {
  new: Candidate[];
  missing: Vault[];
  moved: MovedVault[];
  unreachable: string[];
}

export const api = {
  status: () => invoke<Status>("status"),
  unlock: (password: string) => invoke<void>("unlock", { password }),
  lock: () => invoke<void>("lock"),
  /** Bloqueo por inactividad: Rust oculta la ventana en la bandeja y después bloquea. */
  lockIdle: () => invoke<void>("lock_idle"),
  helloStatus: () => invoke<HelloStatus>("hello_status"),
  helloEnable: (password: string) => invoke<void>("hello_enable", { password }),
  helloDisable: () => invoke<void>("hello_disable"),
  /** Borra todos los datos cifrados; la app vuelve al primer uso. */
  /** Recoge los cambios que otro equipo haya sincronizado en el fichero de datos; true si hubo alguno. */
  syncData: () => invoke<boolean>("sync_data"),
  dataLocation: () => invoke<DataLocation>("data_location"),
  /** Rust abre el cuadro de selección y aplica el cambio; null = el usuario canceló. */
  changeDataLocation: (action: DataAction, moveData: boolean) =>
    invoke<DataLocation | null>("change_data_location", { action, moveData }),
  resetData: () => invoke<void>("reset_data"),
  /** ¿La app arranca con el sistema? (lo dice el propio sistema, no un fichero nuestro) */
  autostartStatus: () => invoke<boolean>("autostart_status"),
  setAutostart: (enabled: boolean) => invoke<boolean>("set_autostart", { enabled }),
  exportConfig: (path: string) => invoke<void>("export_config", { path }),
  importConfig: (path: string, password: string, mode: ImportMode) =>
    invoke<ImportSummary>("import_config", { path, password, mode }),
  helloUnlock: () => invoke<void>("hello_unlock"),
  changeMasterPassword: (password: string) => invoke<void>("change_master_password", { password }),
  listVaults: () => invoke<Vault[]>("list_vaults"),
  addVault: (input: VaultInput) => invoke<Vault>("add_vault", { input }),
  updateVault: (id: string, input: VaultInput) => invoke<Vault>("update_vault", { id, input }),
  deleteVault: (id: string) => invoke<void>("delete_vault", { id }),
  scanFolder: (path: string) => invoke<Candidate[]>("scan_folder", { path }),
  importCandidates: (items: { client: string; path: string }[]) =>
    invoke<number>("import_candidates", { items }),
  setFavorite: (id: string, favorite: boolean) => invoke<void>("set_favorite", { id, favorite }),
  getPrefs: () => invoke<Prefs>("get_prefs"),
  setPrefs: (update: PrefsUpdate) => invoke<Prefs>("set_prefs", { update }),
  /** Abre el cuadro de Rust para elegir putty.exe; null si se cancela. */
  pickPutty: () => invoke<Prefs | null>("pick_putty"),
  clearPutty: () => invoke<Prefs>("clear_putty"),
  ignoreUpdate: (version: string | null) => invoke<Prefs>("ignore_update", { version }),
  setTrayLanguage: (language: Lang) => invoke<void>("set_tray_language", { language }),
  setShortcut: (shortcut: string | null) => invoke<Prefs>("set_shortcut", { shortcut }),
  /** Motivo por el que el atajo global no está activo (null = activo o sin atajo). */
  shortcutStatus: () => invoke<unknown | null>("shortcut_status"),
  openVault: (id: string) => invoke<void>("open_vault", { id }),
  openTree: (id: string) => invoke<VaultTree>("open_tree", { id }),
  closeVault: () => invoke<void>("close_vault"),
  touchVault: (id: string) => invoke<void>("touch_vault", { id }),
  entryDetail: (id: string, entry: string) => invoke<EntryDetail>("entry_detail", { id, entry }),
  entryTotp: (id: string, entry: string) => invoke<Totp>("entry_totp", { id, entry }),
  /** Mostrar en pantalla: solo `password` o `custom:<nombre>`. */
  revealSecret: (id: string, entry: string, field: string) => invoke<string>("reveal_secret", { id, entry, field }),
  /** Copia desde Rust: el valor no pasa por la interfaz. */
  copySecret: (id: string, entry: string, field: string) => invoke<void>("copy_secret", { id, entry, field }),
  /** Copia un texto elegido en la interfaz (p. ej. la contraseña de un fichero exportado), con el mismo
   * borrado automático que un secreto del vault. */
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  /** Abre «Guardar como» en Rust; devuelve false si el usuario cancela. */
  saveAttachment: (id: string, entry: string, name: string) => invoke<boolean>("save_attachment", { id, entry, name }),
  /** Exporta una carpeta (con todo su contenido) a un `.kdbx` nuevo propio: su carpeta de nivel superior
   * se llama `vaultName` (para saber de qué vault viene sin abrirlo); `title` nombra la carpeta elegida
   * (se conserva como subcarpeta si no es la raíz del vault) y sugiere el nombre de fichero. Devuelve
   * false si se cancela el guardado. */
  exportGroup: (id: string, group: string, vaultName: string, title: string, password: string) =>
    invoke<boolean>("export_group", { id, group, vaultName, title, password }),
  /** Exporta una sola entrada, suelta, a un `.kdbx` nuevo propio, dentro de una carpeta llamada `vaultName`. */
  exportEntry: (id: string, entry: string, vaultName: string, title: string, password: string) =>
    invoke<boolean>("export_entry", { id, entry, vaultName, title, password }),
  /** Copia desde Rust un informe de texto con las credenciales de esas entradas; devuelve cuántas incluye. */
  copyReport: (id: string, entries: string[], includeCustom: boolean, includeNotes: boolean, lang: string) =>
    invoke<number>("copy_report", { id, entries, includeCustom, includeNotes, lang }),
  /** Comprueba si el vault abierto se puede reescribir sin perder nada (tarda: cifra una copia). */
  editStatus: (id: string) => invoke<EditStatus>("edit_status", { id }),
  entryForEdit: (id: string, entry: string) => invoke<EntryForm>("entry_for_edit", { id, entry }),
  /** Con `entry` la modifica; sin ella crea una en `group`. `force`: aunque KeePassXC lo tenga abierto. */
  saveEntry: (id: string, entry: string | null, group: string | null, input: EntryInput, force: boolean) =>
    invoke<Saved>("save_entry", { id, entry, group, input, force }),
  addGroup: (id: string, parent: string, name: string, force: boolean) => invoke<Saved>("add_group", { id, parent, name, force }),
  entryHistory: (id: string, entry: string) => invoke<EntryVersion[]>("entry_history", { id, entry }),
  revealVersionSecret: (id: string, entry: string, version: number, field: string) =>
    invoke<string>("reveal_version_secret", { id, entry, version, field }),
  copyVersionSecret: (id: string, entry: string, version: number, field: string) =>
    invoke<void>("copy_version_secret", { id, entry, version, field }),
  restoreVersion: (id: string, entry: string, version: number, force: boolean) =>
    invoke<Saved>("restore_version", { id, entry, version, force }),
  trashTree: (id: string) => invoke<VaultTree>("trash_tree", { id }),
  trashEntry: (id: string, entry: string) => invoke<EntryVersion>("trash_entry", { id, entry }),
  restoreItem: (id: string, item: string, force: boolean) => invoke<Saved>("restore_item", { id, item, force }),
  /** Sin `item` vacía la papelera. */
  purgeTrash: (id: string, item: string | null, identity: Identity, force: boolean) =>
    invoke<Saved>("purge_trash", { id, item, identity, force }),
  deleteEntry: (id: string, entry: string, identity: Identity, force: boolean) =>
    invoke<Saved>("delete_entry", { id, entry, identity, force }),
  /** Solo carpetas vacías. */
  deleteGroup: (id: string, group: string, identity: Identity, force: boolean) =>
    invoke<Saved>("delete_group", { id, group, identity, force }),
  /** Lee los QR de la pantalla (la ventana se oculta un instante). */
  scanQr: (id: string) => invoke<ScannedOtp[]>("scan_qr", { id }),
  hasBackup: (id: string) => invoke<boolean>("has_backup", { id }),
  restoreBackup: (id: string) => invoke<void>("restore_backup", { id }),
  openLink: (url: string) => invoke<void>("open_link", { url }),
  rdpTarget: (id: string, entry: string) => invoke<string>("rdp_target", { id, entry }),
  openRdp: (id: string, entry: string, passwordField: string | null) =>
    invoke<void>("open_rdp", { id, entry, passwordField }),
  sshTarget: (id: string, entry: string) => invoke<string>("ssh_target", { id, entry }),
  openSsh: (id: string, entry: string, passwordField: string | null) =>
    invoke<void>("open_ssh", { id, entry, passwordField }),
  getSettings: () => invoke<Settings>("get_settings"),
  setKeepassxcPath: (path: string | null) => invoke<Settings>("set_keepassxc_path", { path }),
  setDefaultKeyfile: (path: string | null) => invoke<Settings>("set_default_keyfile", { path }),
  setTemplate: (path: string | null) => invoke<Settings>("set_template", { path }),
  createFromTemplate: (name: string, folder: string) => invoke<Vault>("create_from_template", { name, folder }),
  detectKeepassxc: () => invoke<Settings>("detect_keepassxc"),
  listWatched: () => invoke<WatchedView>("list_watched"),
  clearIgnored: () => invoke<void>("clear_ignored"),
  addWatched: (path: string) => invoke<void>("add_watched", { path }),
  removeWatched: (path: string) => invoke<void>("remove_watched", { path }),
  checkWatched: () => invoke<SyncReport>("check_watched"),
  ignorePaths: (paths: string[]) => invoke<void>("ignore_paths", { paths }),
  relocateVaults: (items: { id: string; path: string }[]) => invoke<number>("relocate_vaults", { items }),
  deleteVaults: (ids: string[]) => invoke<number>("delete_vaults", { ids }),
};

export const errMsg = errorText;

/** Nombre que se muestra de una entrada: su título o, si no tiene, el usuario. Vacío si no hay ninguno. */
export const entryName = (e: { title: string; username: string }) => e.title.trim() || e.username.trim();
