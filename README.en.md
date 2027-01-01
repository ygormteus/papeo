<p align="center">
  <img src="assets/logo.svg" width="96" alt="Papeo logo">
</p>

<h1 align="center">Papeo</h1>

<p align="center">
  <b>WhatsApp, Telegram, Discord and other sites in a single app.</b><br>
  For Mac and Windows. Free and open source.
</p>

<p align="center">
  <a href="README.md">Português</a> · <b>English</b>
</p>

<p align="center">
  <a href="https://github.com/ygormteus/papeo/releases/latest"><b>⬇️ Download Papeo</b></a>
</p>

![Papeo home screen](assets/screenshots/en/inicio-claro.png)

## What it does

Instead of keeping many browser tabs open, you put everything in one window:

- 💬 **WhatsApp, Telegram, Discord, Slack, Teams and Nextcloud Talk** ready to use, plus any other site you want.
- ✉️ **Gmail, Outlook and other email**, through the website (webmail) or through **Papeo's own email reader** (IMAP). The reader is lighter and has folders, search, attachments, drafts and an editor with bold, lists, colors and links.
- 🗨️ **Nextcloud Talk** also works in the Papeo reader, without loading the whole site. **WhatsApp** has a similar reader, still experimental.
- 📥 **Communication hub**: combined inboxes, follow-ups, contacts and search across the readers.
- 📄 **Documents**: open and edit Excel spreadsheets, Word documents and PDFs, including the ones in your Nextcloud.
- ✅ **Tasks, reminders and notes** linked to your chats.
- 🪟 **Split screen** with two or three accounts (WhatsApp and email, for example). Or open an account in a **separate window**, for another monitor.
- 👥 **More than one account** of the same app, such as a **Personal** and a **Work** WhatsApp, each with its own login.
- 🔔 **Native notifications**, with an unread counter (also when the sidebar is collapsed). You can **reply right from the notification**.
- 💭 **Mini window** in the menu bar (Mac) or system tray (Windows): read the latest chats and reply without opening the app.
- 🌙 **Do not disturb**: silence everything for 1 hour, 8 hours or on a schedule (such as 10 PM to 7 AM).
- 🔒 **Lock with Touch ID** (Mac) or **Windows Hello**, so nobody else reads your chats.
- 🧊 **Memory savings**: accounts you are not using can "sleep".

The interface is available in English and Portuguese.

## How to install

### 1. Download the right file

Open the [download page](https://github.com/ygormteus/papeo/releases/latest) and choose:

| Your computer | File |
|---|---|
| Mac (Apple chip or Intel processor) | the one ending in `universal.dmg` |
| Windows 10 or 11 | the one ending in `setup.exe` |

### 2. Install

**On Mac**

1. Open the `.dmg` file and drag **Papeo** to the **Applications** folder.
2. Open Papeo. The first time, the Mac will warn you that it does not know the developer. This is expected, because Papeo does not have Apple's paid signature yet.
3. Go to **System Settings → Privacy & Security**, scroll down to the message about Papeo and click **Open Anyway**.

<details>
<summary>Did you see "Papeo is damaged and can't be opened", or did an update fail with "Read-only file system"?</summary>

This is a Mac restriction on files downloaded from the internet. Open the **Terminal** app, paste the line below and press Enter:

```sh
xattr -dr com.apple.quarantine /Applications/Papeo.app
```

Then open Papeo as usual.
</details>

**On Windows**

1. Open the `setup.exe` file. It installs without asking for an administrator password.
2. If **"Windows protected your PC"** appears, click **More info → Run anyway**.

Mac: macOS 14 (Sonoma) or later. Windows: 10 or 11.

## Getting started

### Add your accounts

Click **Add service**, choose WhatsApp, Telegram, Discord, Slack, Teams, Nextcloud Talk, Gmail, Outlook, **Other email** or **Other site**, and click **Continue**. Then sign in as you would in the browser (for WhatsApp, scan the QR code with your phone).

For **Outlook**, choose whether the account is personal (Outlook.com, Hotmail) or work/school (Microsoft 365) when you add it. To get alerts, turn on **Settings → General → Notifications** in Outlook itself.

For email outside Gmail and Outlook (accounts from your provider or your own domain), choose **Other email**.

For email accounts and Nextcloud Talk, choose how to open them in **Open as**:

- **Site:** same as in the browser, with your usual login. To get new email alerts in Gmail, turn on **Settings → Desktop notifications** inside Gmail itself.
- **Papeo reader:** much lighter, because it does not load the site. For email, enter the IMAP server and the password (for Gmail, an [app password](https://myaccount.google.com/apppasswords)). Papeo already suggests the server for the most common providers. For Talk, click **Connect to Talk** and approve access in the browser. Whenever you need it, **Open site** shows the full page.

![Add service window](assets/screenshots/en/adicionar.png)

There are also shortcuts for Instagram Direct, Messenger, LinkedIn, Meta Business Suite, Google Chat, Bluesky and Element. They open the official site, and each provider decides whether its site works inside the app.

To have **two accounts of the same app**, just add it again (or right-click → **Add another account**). Tip: use names such as "Personal" and "Work" to tell them apart.

### Email in the Papeo reader

With the account open in the reader, you get the server folders, search, filters (unread, starred, with attachments), archive, move, mark as spam, and reply or forward, without loading the site.

![Papeo email reader](assets/screenshots/en/leitor-email.png)

You can also:

- **Search with filters** (from, to, subject and period), in the open folder or in the others.
- **Snooze** a message: it leaves the list and returns to the top at the time you choose, while Papeo is open.
- **Reply to a meeting invitation**. **Add to calendar** opens the event in your computer's calendar app, and **Create reminder** creates a task.
- **Create, rename and delete folders**, and empty Trash and Spam, from the folder's **⋯** menu. Emptying deletes the messages forever.
- Create **Rules** to move or mark new email. They work while Papeo is open and never delete anything.
- **Send from another address** of yours, registered in **My addresses**, if the provider allows it.
- **Read email offline**: turn it on in **Settings → General → Email** to keep encrypted messages on your computer.

In **Compose**, drag files to attach them or paste an image into the text. The formatting bar has text size, bold, italic, underline, color, lists, quote, alignment and link. The signature (also formatted) is under **Signature**, and sending can be undone for a few seconds (**Settings → General → Undo send**).

In **More options**, you can schedule the email or ask for a reminder if no one replies. Scheduled email goes out while Papeo is open.

![Email editor with formatting](assets/screenshots/en/editor-email.png)

### WhatsApp in the Papeo reader (experimental)

When adding WhatsApp, choose **Open as → Papeo reader**. It talks directly to WhatsApp, without loading the site, and uses less memory. You link it as a connected device, with the QR code or a pairing code.

![Papeo WhatsApp reader](assets/screenshots/en/leitor-whatsapp.png)

You can send and receive photos, documents and voice messages, reply with a quote, label messages and **transcribe audio on your own computer**. Before transcribing, download the model in **Settings → General → Audio transcription**.

**This is an unofficial client.** If you prefer WhatsApp Web, use **Open site**.

### Communication hub

The **Communication hub** button in the top bar gathers what needs your attention in the readers:

- **Unified inbox**, with the email accounts you choose;
- **Follow-ups**, to remember to reply or to chase an answer;
- reader search, contacts, **Outgoing** email and saved split-screen workspaces.

![Communication hub with the unified inbox](assets/screenshots/en/central.png)

There is also an optional **local assistant** that summarizes, translates or suggests replies, using Ollama installed on your computer. See [how to use the hub and the assistant](COMUNICACAO.md) (in Portuguese).

### Two or three accounts at the same time

- **Split screen:** drag an account from the sidebar to the left or right of the content, use the **Split screen** button in the top bar, or right-click → **Open in split view**. Drag the divider to change the size. **Close split view** goes back to a single account. Panels can sit side by side or one above the other.
- **Separate window:** right-click → **Open in separate window** (or use the button in the top bar). The account moves to its own window, which you can take to another monitor. Closing that window returns the account to the main one.

![Split screen with email and Talk](assets/screenshots/en/tela-dividida.png)

### Customize with a right-click

**Right-click** an account in the sidebar to change its name, color and emoji, mute notifications, put it to sleep, change the order, open it in split view or in a separate window, or remove it.

![Right-click menu](assets/screenshots/en/menu.png)

### Make it yours

In **Settings** you choose the theme (light, dark or pure black), the language (Portuguese or English), do not disturb, the password lock, email signatures, the downloads folder and whether Papeo opens with the computer.

![Settings screen](assets/screenshots/en/configuracoes.png)

### Reply without opening the app

Click the Papeo icon in the **menu bar** (Mac, at the top) or in the **system tray** (Windows, near the clock). A small window opens with the latest chats: type your reply and press **Enter**. Right-click the icon for a menu with accounts, do not disturb and lock.

![Mini window with recent chats](assets/screenshots/en/mini-janela.png)

WhatsApp and Telegram notifications also show **Reply**: type right there and send.

### Tasks, reminders and notes

While chatting with someone, click the **notepad** button in the top bar (or press `⌘ ⇧ N` / `Ctrl Shift N`). A panel opens next to the chat, which stays visible:

- **New task:** type it and, if you want, choose when to be reminded (*In 1 h*, *Today 6 PM*, *Tomorrow 9 AM*…). Dates typed in the task text are only recognized in Portuguese, such as "amanhã 15h".
- The task stays **linked to the chat**: a reminder arrives at the chosen time, and one click opens that chat in the right account. For a standalone task, remove the link with ✕.
- **Repeat:** every day, weekdays, every week or every month.
- **Notes:** a notepad per contact (preferences, agreements, history), saved automatically.

Everything also appears in **Tasks** (sidebar), in the **For today** card on Home, in the mini window and in search (`⌘ K`). You can snooze a reminder for 1 hour or complete it right from the notification.

### Spreadsheets, documents and PDFs

In **Documents** (sidebar), create or open files without leaving Papeo:

- Excel **spreadsheets** (`.xlsx`), with formulas and multiple sheets;
- Word **documents** (`.docx`), with styles, tables and images, and PDF export;
- **PDFs**: read, annotate, fill in forms, add a visual signature, organize pages and merge files. The visual signature is not a digital signature.

![Spreadsheet open in Papeo](assets/screenshots/en/planilha.png)

With a Nextcloud account, **Files** shows your cloud folders. What you edit in Papeo is saved back to the server.

### View attachments before downloading

With **Settings → Files → Attachments → Preview first**, a spreadsheet, PDF, document or photo someone sends you opens in a Papeo window when you click it, without going to the downloads folder. From there:

- **Save** keeps it in the downloads folder;
- **Edit in Papeo** opens spreadsheets and documents in the Papeo editor; PDFs open in the reader;
- **Open in app** opens it in Excel, Word, your PDF reader and so on for editing (Papeo saves a copy to the downloads folder first, so your edits are not lost);
- closing discards the file.

On Mac, the preview is the same as Quick Look (space bar in Finder) and also shows Excel, Word and PowerPoint. On Windows, PDFs and images appear in the window; Excel and Word files go through **Edit in Papeo** or **Open in app**. Other file types are saved directly.

In the email reader, attachments appear at the top of the message: click to view, or use the button next to it to save.

### Dark theme

![Papeo in the dark theme](assets/screenshots/en/inicio-escuro.png)

## About memory use

In **Settings → System → Memory**, choose a profile for the account sites.

- **Performance** is the default. It reopens the sites from the last session and keeps the times you chose.
- **Balanced** reopens up to five automatic sites and hibernates those left unused for 30 minutes.
- **Economy** loads automatic sites when you open them, keeps up to three, and hibernates after 15 minutes without use.

In **Services → Memory use**, select **Always active** for accounts that must keep sending alerts. Use **On demand** to open a site only when you need it and hibernate it after one minute without use. In **Automatic**, choose a custom time or **Use profile**. A custom time replaces the profile's idle time. The overall limits still apply.

**While a site is hibernated, its alerts stop.** The connected email and Talk readers work without the site. The WhatsApp reader is experimental and only connects if you choose to link it.

The **Papeo memory target** is optional. When the estimate goes over the target, Papeo first hibernates the automatic sites that have been unused the longest. It preserves always-active accounts, screens in use and detected activity such as calls, playback, downloads and drafts. This can keep usage above the target. **Reload heavy service** still applies per account.

On Windows with a compatible WebView2, Papeo also asks the browser to reduce the memory of hidden sites without suspending their scripts.
In **Balanced** or **Economy**, if Windows still has little RAM available, Papeo may hibernate one inactive automatic site at a time. Accounts that are in use, have active drafts, media or downloads, are always active or have a custom time are protected from this early hibernation.
When reopening several accounts, Papeo prioritizes the pinned ones and adjusts the pause between them according to how the sites respond and the load on the computer. Configured readers have priority in preloading.
The [experimental mode with WebView2 profiles](CONTRIBUTING.md) (in Portuguese) only affects new accounts, when explicitly enabled.

## Keyboard shortcuts

| Action | Mac | Windows |
|---|---|---|
| Go to the home screen | `⌘ 0` | `Ctrl 0` |
| Go to account 1, 2, 3… | `⌘ 1` … `⌘ 9` | `Ctrl 1` … `Ctrl 9` |
| Find an account | `⌘ K` | `Ctrl K` |
| Search email, chats, documents and tasks | `⌘ ⇧ F` | `Ctrl Shift F` |
| Add service | `⌘ N` | `Ctrl N` |
| Settings | `⌘ ,` | `Ctrl ,` |
| Lock now | `⌘ L` | `Ctrl L` |
| Tasks and notes for the chat | `⌘ ⇧ N` | `Ctrl Shift N` |
| Switch between work and personal | `⌘ ⇧ M` | `Ctrl Shift M` |
| Zoom in / out | `⌘ +` / `⌘ −` | `Ctrl +` / `Ctrl −` |
| Reset zoom to 100% | `⌘ ⇧ 0` | `Ctrl Shift 0` |

In the **email reader**: `?` shows the list of shortcuts, `/` searches, `j`/`k` (or the arrows) move through the list, `r` replies, `a` replies to all, `f` forwards, `e` archives, `#` deletes, `s` stars, `u` marks as unread and `Esc` clears the selection. In the editor, `⌘ B`/`I`/`U` (Windows: `Ctrl`) format text and `⌘ K` creates a link.

## Frequently asked questions

**Do my chats go through Papeo or any server of its own?**
Papeo connects to the sites and servers of your accounts. Chats do not go through a Papeo server. The readers may keep local data to open faster or work offline. You control the version check in **Settings → System**.

The local assistant only processes the excerpt you reviewed and authorized, using Ollama on this computer. [See the privacy limits and how to use it](COMUNICACAO.md#experimente-o-assistente-local) (in Portuguese).

**How do I update?**
Papeo checks for a new version every 2 hours. When there is one, **Update and restart** appears in the sidebar, with **See what's new** so you can read about the changes first. Just click it; you stay signed in. After updating, Papeo shows what changed once. If you prefer, choose **Update automatically** in **Settings → System**.

**I'm not getting notifications. What should I do?**
Check that the account is not sleeping (in the Papeo reader, that Home does not show a rejected password), that its notifications are on, that **do not disturb** is off and that the computer allows notifications from Papeo.

**An account shows as "disconnected".**
The login expired. Open the account and sign in again.

**The microphone or camera doesn't work.**
Right-click the account → **Customize…** and allow the microphone and camera. Also check the system permission (Mac: **System Settings → Privacy & Security**; Windows: **Settings → Privacy**).

**How do I move to another computer?**
In **Settings → Data**, export the file and import it on the other computer. Accounts, preferences, tasks and notes go along. Logins and email passwords do not: sign in to each account again.

**How do I uninstall and erase everything?**
Before uninstalling, remove each account (right-click → **Remove…**); this erases the logins from that computer. Then delete the app as usual.

## Privacy

- Each account is kept **separate**, with its own login.
- Removing an account **erases** its data from the computer.
- You choose what appears in notifications: the whole message, only the sender, or nothing.
- The lock hides all chats until you use Touch ID, the password or Windows Hello.
- You can hide the Papeo window from recordings and screen sharing.
- Tasks and notes can be part of the backup and the sync you set up. Communication hub records stay on this computer only.
- In the Papeo reader, email goes straight from your computer to the IMAP/SMTP server, and Talk straight to the Nextcloud server. Passwords stay on this computer only (on Windows, in Credential Manager; on Mac, in a file only your user can read), outside the backup and sync. For Talk, Papeo uses an app password that you approve in the browser: it never sees your account password.
- Remote images in emails are blocked until you ask for them, so the sender does not know when you opened the message.

## For developers

To build, test and publish versions, see the [contribution guide](CONTRIBUTING.md) (in Portuguese).

## Who makes it

Papeo is created and maintained by **[Ygor Moura](https://github.com/ygormteus)**. Found a problem or have an idea? [Open an issue here](https://github.com/ygormteus/papeo/issues).

## License

[GPL-3.0](LICENSE): you are free to use, study, modify and share Papeo. Anyone who distributes a modified version must publish its source code too.

Includes [RNNoise](https://gitlab.xiph.org/xiph/rnnoise) (BSD-3-Clause, Xiph.Org and contributors), compiled to WebAssembly by [Jitsi](https://github.com/jitsi/rnnoise-wasm) (Apache-2.0), used to clean up voice messages. Licenses and origin in [`src-tauri/vendor/rnnoise`](src-tauri/vendor/rnnoise).

Includes the fonts [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic) (The Noto Project Authors) and [Dancing Script](https://github.com/googlefonts/DancingScript) (The Dancing Script Project Authors), both under the SIL Open Font License 1.1, used in the text and signature written by the PDF editor. Licenses in [`crates/papeo-pdf/fonts`](crates/papeo-pdf/fonts).

## Continuous integration

The `Qualidade` check runs on PRs and on demand on Linux. It verifies the interface types, tests and build, and the `papeo-core` tests. Release self-tests remain separate.
