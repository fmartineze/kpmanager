<div align="center">

[Español](README.md) · **English**

<img src="design/icon.png" width="120" alt="KP Manager" />

# KP Manager

**All your KeePass vaults, one click away.**
A fast, secure launcher for anyone who keeps one `.kdbx` per client.

[Download](https://github.com/fmartineze/kpmanager/releases/latest) · [How to use](#how-to-use) · [Security](#security)

</div>

<p align="center">
  <img src="docs/screenshots/en/search.png" width="32%" alt="Instant search with the first match highlighted" />
  <img src="docs/screenshots/en/add-folder.png" width="32%" alt="Adding a folder and choosing whether to watch it" />
  <img src="docs/screenshots/en/settings.png" width="32%" alt="Settings: theme, language, global shortcut and tray" />
</p>

<p align="center"><sub>Screenshots use fictional data.</sub></p>

---

## What is it?

If you work with many clients and keep each one's credentials in its own KeePass database, opening them is a constant detour: find the folder, locate the file, open KeePassXC, pick the file, type the password and point to the keyfile.

**KP Manager** gathers all those vaults into a single list. Search for the client, press **Enter** and browse its vault from the app itself (or **Shift + Enter** to open it in KeePassXC, already unlocked).

> KP Manager **does not store your website passwords**: they stay in your `.kdbx` files. It only remembers where each vault is and, if you want, the password and keyfile used to open it, and it stores all of that encrypted. When you browse a vault it reads it in memory; it only writes to the file when **you save a change** (see [Editing and adding](#editing-and-adding)).

## Features

- 🔎 **Instant search** as you type, ignoring case and accents.
- ⌨️ **Keyboard-first:** type, ↑↓ arrows and **Enter** to open.
- 🗂️ **Browse the vault without opening KeePassXC:** groups, entries with their icons, search, copy username/password/TOTP code, notes in **Markdown** and **attachment** download.
- ✏️ **Edit and add:** new entries and folders, a password generator and TOTP codes **read from the QR on your screen**, with a compatibility check and a `.bak` copy.
- 🖥️ **SSH and Remote Desktop with one key** from an entry's address (console or PuTTY), with optional ports in custom fields.
- 📤 **Report to share:** copies as text the credentials of one entry, or of the ones you pick in a folder, to paste into a secret-sharing tool with expiring links (Password Pusher and the like). With security warnings; it never reaches the Windows history and the clipboard clears itself.
- 📦 **Export to a new `.kdbx`:** a whole folder (with everything in it) or a single entry, to its own independent file protected with a password you choose, with memorable-password suggestions.
- ⭐ **Favorites and recents:** pin your most-used clients on top; the rest is sorted by last use (or alphabetically).
- 📁 **Import whole folders:** the client takes the name of the folder that contains the `.kdbx`. No duplicates.
- 🏷️ **Tags** ("Hosting", "Accounting"…) to group clients and filter the list with one click; they are searchable too.
- 👁️ **Watched folders:** the app tells you when a new vault appears or one disappears, and asks what to do.
- 🔐 **Encrypted credentials** with your own master password, and unlock with **Windows Hello** (fingerprint, face or PIN).
- 🔑 **Default keyfile** so you don't have to repeat it on every vault.
- 🪟 **Always at hand:** it lives in the system tray and opens from any application with a configurable **global shortcut** (`Ctrl + Alt + K` by default).
- 🔔 **New-version notices** with the download link; you can ignore a version or turn the check off.
- 🚀 **Start with Windows** (optional): it starts hidden in the tray and locked, ready for the shortcut.
- 📍 **You choose where the data file is stored** (on first run or later in *Settings → Data*): move it to another folder or use one you already have, for example from another computer.
- 💾 **Export and import** the whole configuration in an encrypted file, for backups or moving to another computer.
- 🌗 **Light, dark or system theme**, your choice.
- 🌍 **Spanish and English.** It picks one automatically from the Windows language (Spanish if it is Spanish, English otherwise) and you can fix it in Settings.

## Installation

**Requirements:** Windows 10 or 11 and [KeePassXC](https://keepassxc.org/download/) installed.

1. Go to the [**Releases**](https://github.com/fmartineze/kpmanager/releases/latest) page.
2. Download the installer (`.exe` or `.msi`) and run it.
3. Open **KP Manager** from the Start menu.

The `.exe` installer is shown in **Spanish** if Windows is in Spanish and in **English** otherwise. The `.msi` is published in two versions, `es-ES` and `en-US`: pick the one in your language.

> **Windows SmartScreen warning.** Since 0.6.0 the installers are signed by **MARTINEZ ESTELLES, S.L.**, but Windows may still show "Windows protected your PC" while the certificate builds reputation. Check the publisher and click **More info → Run anyway**. If you'd rather not trust the binary, you can [build it yourself](#build-from-source).

Linux and macOS are not available yet; the code is prepared for them and they will come in a future version.

## How to use

### First run

1. Create a **master password**. It encrypts the settings and any credentials you save. **It cannot be recovered**: if you lose it, you will have to start from scratch (your `.kdbx` files are not affected).
2. KP Manager detects KeePassXC by itself. If it is in an unusual location, set it in **Settings**.

### Adding your vaults

- **By hand:** the **＋** button → choose the `.kdbx`, and optionally the password and keyfile.
- **A whole folder:** the **Folders** button → **Add folder**. You'll see the `.kdbx` files found; tick the ones you want and they are added using their folder name as the client. Ones you already had show as "already added".

### Opening a vault

Type part of the client's name and press **Enter** (or click its row): the vault opens **inside the app**, with its groups and entries. If the client has no saved password or keyfile, it opens in KeePassXC directly. With **Shift + Enter** (or the "Open in KeePassXC" button inside the vault) it always opens in KeePassXC, already unlocked.

Inside the vault: `↑` `↓` and **Enter** to move and open, **Backspace** to go up a level and **Esc** to return to the client list (there is also a home button). Search covers both folders and entries. Entries without a title show their username. From an entry (or from a folder, choosing which ones) you can generate a **report to share**: a warning reminds you to send it with an expiring-link secret tool, not by email or chat. On each entry you can **copy** the username, password, one-time code (TOTP) or notes, **show** the password for a few seconds, open the address (you see the real link first) and **save attachments**. Notes are read as **Markdown** (you can switch to plain text). To move, rename folders or manage attachments, open the vault in KeePassXC.

You can also **export** a whole folder (with everything in it) or a single entry to a new, independent `.kdbx` file: you're asked for a password to protect it (with memorable-password suggestions to pick from), separate from this vault's own.

**Inside an entry** the keyboard works too: `↑` `↓` move through the fields and a line at the bottom shows the available actions. With a field highlighted, **C** copies it and **V** shows or hides the password; **Enter** opens the notes expanded (Markdown or text) or, on the address, opens the link; **Shift + Enter** opens the vault in KeePassXC.

#### New vaults from a template

Pick a `.kdbx` as template in **Settings → Vaults**. Then, in **Add vault → Create from template**, give a name and a folder: it is copied (never overwriting), added to the list and its form opens so you can save the password, which is the template's.

#### Editing and adding

Inside a vault you have **New entry** (`Shift + N`) and **New folder** (`Shift + F`) at the bottom of the list, and **Edit** (`F2`) on each entry. Save with `Ctrl + S`.

- **One-time code:** “Read QR from screen” hides the window for a moment, looks for the QR on every monitor and shows the service, account and current code for you to confirm. The capture never goes through the clipboard or the disk. You can also type the key. HOTP and the Google Authenticator “export accounts” QR are not supported.
- **History:** each edit keeps the previous version in the entry, within the vault's limits. With **History** (`H`), at the bottom of the entry, you can view the versions, copy their data and **restore** one; the current one goes into the history, so it can be undone. Attachments are not restored.
- **Only when it is safe:** on opening a vault the app saves it *in memory* and compares it with the original. If anything would be lost, or the format is older than KDBX 4, it stays **read-only** and says why. A KDBX 4.0 file becomes 4.1 on its first save.
- **Previous copy:** before the first change of each opening, `name.kdbx.bak` is created next to the vault (it is not detected as a vault). If the file stops opening, the app offers to restore it and keeps the damaged one as `.damaged`. The copy holds the earlier passwords and, if the folder is synced, it is synced too.
- **Deleting:** entries and empty folders (`Del`), confirmed with the master password or Windows Hello. They go to the vault's recycle bin; if it is disabled, they are removed for good.
- **Recycle bin:** the last folder of the top level; there you can view what was deleted, **restore** it to its folder, delete it permanently or empty the bin (the last two ask for the same confirmation).
- **No overwriting:** if the file changed since you opened it, nothing is saved, and if KeePassXC has it open you are warned first.

#### Connecting by SSH or Remote Desktop

With the **address** highlighted, **S** opens an **SSH** connection and **T** opens **Remote Desktop** (Terminal Server). The host comes from the address (`https://192.168.0.11:66` or `server.local`) and the user is the entry's; Remote Desktop accepts `DOMAIN\user`. The port is not taken from the address: if the entry has the custom fields **`SSH-PORT`** or **`RDP-PORT`** with a valid port (1 to 65535) it is used; otherwise the default. After confirming, you choose which field is used as the password (the entry's by default): it is copied to the clipboard —clearing itself— so you can paste it into the console, PuTTY or Remote Desktop; it never goes on the command line. The username and address come from the vault, so they are strictly validated (ordinary characters only). SSH can open in a **console** (Windows OpenSSH client) or with **PuTTY**, chosen in **Settings → Vaults → SSH**.

| Shortcut | Action |
| --- | --- |
| `Ctrl + F` | Go to the search box |
| `↑` `↓` | Move through the list |
| `Enter` | Browse the highlighted vault |
| `Shift + Enter` | Open the highlighted vault in KeePassXC |
| `Esc` | Clear the search / return to the client list from a vault |
| `Backspace` | Go up a level inside a vault |
| `C` · `V` | (On an entry) copy the highlighted field · show/hide the password |
| `S` · `T` | (With the address highlighted) open SSH · open Remote Desktop |
| `Ctrl + Alt + K` | Open KP Manager from anywhere *(configurable)* |

### Tags

In each client's form (pencil) you can add **tags**: type and press **Enter** or comma (up to 8 per client; they autocomplete from the ones you already use). They show up:

- as a **filter bar** under the search box, with how many clients each one has: one click filters, another removes the filter;
- as a badge on the row (the first tag and a "+N" if there are more);
- in **search**: typing "acc" also finds clients tagged "Accounting".

### Watched folders

When you add a folder, the app asks whether you want to **keep watching it**. If you say yes, every time you open the app (and when you come back to it) it checks the folder and tells you about:

- **New vaults:** it asks whether to add them. The ones you dismiss are not suggested again.
- **Moved or renamed vaults:** if a vault is no longer at its path but a `.kdbx` with the same file name
  shows up in another watched folder, it offers to update the path, keeping the password, key file and tags.
  It comes checked when the new file opens with the saved credentials.
- **Vaults that no longer exist:** it asks whether to remove them from the list.

All vaults are checked for this, including those added outside watched folders. They are not considered
deleted if their drive or network share is not reachable (an unplugged USB drive or network).

From **Folders** you can see each folder's status, **rescan it completely** (including dismissed vaults), stop watching it, or suggest the dismissed ones again.

### Windows Hello

In **Settings → Security → Windows Hello**, confirm your master password and enable it. From then on the app unlocks with your fingerprint, face or PIN. If it fails or you cancel it, you can always use the master password. If you change the master password, Hello is disabled and you have to enable it again.

### Backup and moving to another computer

In **Settings → Data → Backup**:

- **Export…** saves your clients, saved credentials, watched folders and preferences in a `.kpm` file. It is **encrypted with your current master password**; nothing leaves in clear text.
- **Import…** asks for the file and the master password it was exported with (which may differ from this computer's). There are two modes:
  - **Merge:** adds the vaults and folders you're missing and leaves what you already have alone.
  - **Replace all:** replaces your data and preferences with the file's. This computer's master password does not change.

Paths are imported as they are: if the `.kdbx` files live at a different path on the new computer, the watched folders will tell you which ones they can't find so you can remove them or add them again.

### Syncing between computers (OneDrive, Google Drive…)

Keep the data file in a synced folder (**Settings → Data → Move to another folder…**) and, on the other computer, choose **Use an existing file…** on first run and point to that `vaults.enc`. It opens with the same master password.

- **Changes from several computers:** when you return to the window the app picks up whatever another computer saved, and when saving it applies your change *on top of* the latest file instead of overwriting it. If you change the master password on one computer, the others will ask you to unlock again with the new one.
- **Different versions:** if one computer has a newer version than another and the file format changes, the older version **neither opens nor modifies it**: it tells you to update the app (with a button to download it). Fields a newer version adds are kept even if an older one saves the file. It is best to run the same version everywhere; versions before 0.3.1 do not perform this check.
- **Windows Hello** is per computer: enable it on each one.
- **What is not synced:** preferences (theme, shortcut, file location…) are per computer. `.kdbx` paths are stored as they are, so if they live at a different path on another computer (another Windows user, another drive letter) you will have to fix them.
- Avoid opening the app on two computers at once editing the same thing. If the sync service creates a conflict copy (`vaults (1).enc`), keep the one you want and delete it from the rest with **Use an existing file…**.

### Updates

When you open the app (and every 24 hours if you leave it open) KP Manager checks GitHub for a newer version. If there is one, it tells you with the **link to the download page**, and you can choose:

- **View and download:** opens the version's page in your browser.
- **Later:** it won't tell you about that version again until you reopen the app.
- **Ignore this version:** it won't tell you about that version again, but it will about a later one.

In **Settings → About → Updates** you can **check now**, **be notified again** about the version you ignored, or **turn the check off** completely. The app does not update itself: it only lets you know.

### Theme and language

In **Settings → General → Appearance** you choose the theme (**System**, **Light** or **Dark**) and the language (**Automatic**, **Español** or **English**). The change applies instantly. With "Automatic", the app uses Spanish if Windows is in Spanish and English otherwise.

### System tray

By default, **closing the window does not quit the app**: it stays in the tray and comes back with the global shortcut. To quit it completely, **right-click the tray icon → Quit KP Manager**.

In **Settings → General → Window and list** you can change this behavior and also minimize to the tray. In **Settings → Security → Locking** you can make **the app lock when it is hidden**; it also locks itself after 5 minutes of inactivity.

### Start with Windows

In **Settings → General → Startup** you can make KP Manager start with the system. It does so **without a window and locked**, in the tray: open it with the global shortcut (or the icon) and unlock with Windows Hello. If you uninstall with the `.exe` installer, this startup entry is removed automatically; if you installed with the `.msi`, turn the option off before uninstalling.

## Security

- **Encryption:** your master password is turned into a key with **Argon2id** and everything is encrypted with **XChaCha20-Poly1305**. Nothing is stored in clear text.
- **Passwords sent to KeePassXC:** they travel through the process's standard input, **never** on the command line, where any program could see them.
- **Windows Hello:** the master password is stored encrypted with a key that only Windows hands over after you authenticate with Hello. Copying the app's files is not enough to open it.
- **Your `.kdbx` files only change when you save.** The app writes to a temporary file, checks it by reopening it and only then replaces the original. The decrypted content lives only in memory and is discarded when you go back, when you lock, when the window is hidden (if enabled) or after 5 minutes of inactivity.
- **Passwords do not reach the interface** unless you press "Show" (and they hide again after 10 s). **Copying** is done from the app's core, the TOTP seed never leaves it, and the clipboard clears itself (15 s by default) **only if it still holds what was copied**. On Windows it never reaches the history (Win+V) or the cloud clipboard.
- **Vaults are treated as untrusted content.** Markdown notes are sanitized (no HTML, images, scripts or styles); links show their real address before opening and only `http`, `https` and `mailto` are opened; icons are validated; attachments are saved with a sanitized name, at a location you choose and marked as downloaded from the Internet; and a `.kdbx` that declares an absurd key derivation is rejected before it uses any memory.
- **Screenshots:** the KP Manager window is excluded from screenshots and screen sharing (can be turned off in **Settings → Security**).
- **Known limits:** as with any application, a memory dump or the Windows page file could contain decrypted data while the vault is open. Not supported yet: YubiKey (challenge-response) keys or moving entries or managing attachments.
- **No accounts and no telemetry.** The only internet connection is an anonymous request to GitHub to see whether a new version exists; it sends none of your data and can be turned off in **Settings → About → Updates**.

Where it stores its data (in `%APPDATA%\kpmanager\KPManager\config`):

| File | Contents |
| --- | --- |
| `vaults.enc` | Clients, paths, saved credentials and watched folders. **Encrypted.** You can keep it in another folder (*Settings → Data*); `prefs.json` remembers where. |
| `hello.bin` | Master password protected by Windows Hello. **Encrypted.** |
| `prefs.json` | Theme, language, shortcut, sort order and window options. No sensitive data. |

> 💾 Back up `vaults.enc` if you don't want to lose your saved credentials. To start from scratch, use **Settings → Data → Erase all data** (it asks for confirmation and does not touch your `.kdbx` files). If you forgot the master password and can't get into Settings, close the app and delete that folder.

## FAQ

**Where are my KeePass passwords stored?**
In your `.kdbx` files, as always. KP Manager can only remember each vault's *opening* password if you give it one.

**Do I have to save each vault's password in the app?**
No. It is optional. Without it, KeePassXC opens and asks for it as usual.

**The global shortcut doesn't work.**
If the combination is taken by another application, KP Manager tells you at startup and also in **Settings → General → Quick access**; pick a different one. Other possible causes:

- **A window running as administrator is in the foreground.** Windows does not deliver a normal application's global shortcuts while focus is on an elevated window (for example, an administrator console). Switch focus to another window and try again.
- **Keyboards with an AltGr key.** On some layouts `Ctrl + Alt` is equivalent to `AltGr` and can clash with special characters. Try another combination, such as `Ctrl + Shift + K`.

**Windows Hello doesn't show up in Settings.**
Your computer doesn't have Hello set up or doesn't support it. Set it up in *Windows Settings → Accounts → Sign-in options*.

**Does it work with classic KeePass or KeePass2Android?**
No, only with [KeePassXC](https://keepassxc.org/).

## Build from source

You need [Rust](https://rustup.rs/) (MSVC toolchain on Windows), [Node.js](https://nodejs.org/) 20 or later and the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

```bash
npm install
npm run tauri dev      # run in development
npm run tauri build    # build the installer
cd src-tauri && cargo test   # backend tests
```

Built with [Tauri 2](https://tauri.app/), Rust and React.

## License

[MIT](LICENSE)
