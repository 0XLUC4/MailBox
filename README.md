<div align="center">

<img src="assets/png/icon-128.png" width="88" height="88" alt="Mailbox">

# Mailbox

[English](#english) | [Français](#francais) | [简体中文](#zh-cn)

**[Download](https://github.com/0XLUC4/MailBox/releases/latest) / [Télécharger](https://github.com/0XLUC4/MailBox/releases/latest) / [下载](https://github.com/0XLUC4/MailBox/releases/latest)**

Windows x64 | macOS Apple Silicon | Linux x64

</div>

![Mailbox inbox with sample messages and an open email](docs/images/screenshot.png)

![App icon colours in Settings > Appearance](docs/images/app-icon.png)

<a id="english"></a>

## English

Mailbox brings email, calendars, contacts and tasks together in a native desktop app built with Rust and [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). Read downloaded mail offline, turn a flagged message into a task or accept a meeting invitation directly from your inbox.

### Install and connect

Choose the package for your computer on the [releases page](https://github.com/0XLUC4/MailBox/releases/latest). Replace `X.Y.Z` with the release version.

| System | Package | First launch |
| :--- | :--- | :--- |
| Windows x64 | `Mailbox-X.Y.Z-windows-x64.exe` | Save the file in a writable folder and run it. |
| macOS Apple Silicon | `Mailbox-X.Y.Z-macos-arm64.dmg` | Open the disk image and copy Mailbox to Applications. The app is not notarized. |
| Linux x64 | `Mailbox-X.Y.Z-linux-x64.tar.gz` | Extract the archive and run `./mailbox/mailbox` from the extraction directory. |

1. Select **Add account** and enter your email address. Mailbox looks up your IMAP and SMTP settings.
2. Follow the sign-in options for your provider. If it requires an app password, enter that password in Mailbox.
3. Choose **Settings > Language** to switch languages. Find your version under **Settings > About**.

### Everyday use

| Goal | How |
| :--- | :--- |
| Find mail | Press `Ctrl+E`, type `from:alex@example.org has:attachment` and press Enter. Use the arrow keys to choose a suggestion. |
| Read a conversation | Select the message count above the sender to see other replies. |
| Write or reply | Use `Ctrl+N` for a new message or `Ctrl+R` to reply. Drafts save automatically. Choose **Undo** within five seconds of sending to reopen the draft. |
| Organize your inbox | Use rules, categories and snooze. Hold Shift and press Up or Down to extend or shrink a selection. |
| Sync now | Press `F9` or choose **Home > Send / receive all**. |
| Manage calendars and contacts | Connect CalDAV and CardDAV accounts, or import and export `.ics` calendars and `.vcf` contacts. |
| Preview attachments | Pictures, text, Word documents and, on Windows, the first page of PDFs appear above the message. Select a preview to open the file. |
| Change the app icon | On Windows, pick a colour under **Settings > Appearance > App icon**. |

On macOS, use Command instead of Ctrl for the shortcuts above.

**Storage and privacy.** Mailbox stores downloaded mail in a local SQLite database and saves passwords in the system credential store. Remote images stay blocked until you allow them. Windows and macOS use the system web engine for HTML mail. Linux uses a native renderer with partial CSS support, so complex layouts may look different.

**Updates.** Installed builds check for updates at startup. If the check takes longer than three seconds, Mailbox opens and tries again next time. When an update is found in time, Mailbox verifies its size and SHA-256 checksum before installing and restarting. The installation folder must be writable.

[Build from source](#build) | [Report a bug](https://github.com/0XLUC4/MailBox/issues/new)

<a id="francais"></a>

## Français

Mailbox réunit vos e-mails, calendriers, contacts et tâches dans une application de bureau native développée en Rust avec [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). Consultez vos messages téléchargés hors connexion, transformez un e-mail en tâche en lui ajoutant un indicateur ou acceptez une invitation depuis votre boîte de réception.

### Installer et connecter un compte

Choisissez le fichier adapté à votre ordinateur sur la [page de téléchargement](https://github.com/0XLUC4/MailBox/releases/latest). Dans le nom du fichier, `X.Y.Z` correspond au numéro de version.

| Système | Fichier | Premier lancement |
| :--- | :--- | :--- |
| Windows x64 | `Mailbox-X.Y.Z-windows-x64.exe` | Enregistrez le fichier dans un dossier accessible en écriture et ouvrez-le. |
| macOS Apple Silicon | `Mailbox-X.Y.Z-macos-arm64.dmg` | Ouvrez l’image disque et copiez Mailbox dans Applications. L’application n’est pas notariée par Apple. |
| Linux x64 | `Mailbox-X.Y.Z-linux-x64.tar.gz` | Extrayez l’archive et lancez `./mailbox/mailbox` depuis le dossier d’extraction. |

1. Choisissez **Ajouter un compte** et saisissez votre adresse e-mail. Mailbox recherche les paramètres IMAP et SMTP.
2. Suivez les options de connexion proposées pour votre fournisseur. S’il exige un mot de passe d’application, utilisez celui-ci dans Mailbox.
3. Pour passer au français depuis l’interface anglaise, ouvrez **Settings > Language** et choisissez **Français**. La version installée figure dans **Paramètres > À propos**.

### Au quotidien

| Action | Mode d’emploi |
| :--- | :--- |
| Rechercher un mail | Appuyez sur `Ctrl+E`, saisissez `from:alex@example.org has:attachment`, puis appuyez sur Entrée. Les flèches permettent de choisir une suggestion. |
| Lire une conversation | Cliquez sur le nombre de messages au-dessus de l’expéditeur pour afficher les autres réponses. |
| Écrire ou répondre | Utilisez `Ctrl+N` pour écrire et `Ctrl+R` pour répondre. Les brouillons s’enregistrent automatiquement. Cliquez sur **Annuler** dans les cinq secondes suivant l’envoi pour rouvrir le brouillon. |
| Organiser les messages | Utilisez les règles, les catégories et les rappels. Maintenez Maj et utilisez les flèches haut et bas pour étendre ou réduire la sélection. |
| Synchroniser | Appuyez sur `F9` ou choisissez **Accueil > Tout envoyer / recevoir**. |
| Gérer les calendriers et contacts | Connectez vos comptes CalDAV et CardDAV ou importez et exportez les calendriers au format `.ics` et les contacts au format `.vcf`. |
| Voir les pièces jointes | Images, textes, documents Word et, sous Windows, première page des PDF s’affichent au-dessus du message. Cliquez sur un aperçu pour ouvrir le fichier. |
| Changer l’icône | Sous Windows, choisissez une couleur dans **Paramètres > Apparence > Icône de l’application**. |

Sur macOS, remplacez Ctrl par Command pour les raccourcis ci-dessus.

**Stockage et confidentialité.** Mailbox conserve les messages téléchargés dans une base SQLite locale et les mots de passe dans le gestionnaire d’identifiants du système. Les images distantes restent bloquées jusqu’à votre autorisation. Windows et macOS utilisent le moteur web du système. Sous Linux, le lecteur natif prend en charge une partie du CSS. Les mises en page complexes peuvent donc différer.

**Mises à jour.** La version installée vérifie les mises à jour au démarrage. Si la vérification dépasse trois secondes, Mailbox s’ouvre et réessaie au prochain lancement. Si une mise à jour est détectée à temps, Mailbox contrôle sa taille et son empreinte SHA-256, l’installe et redémarre. Le dossier d’installation doit être accessible en écriture.

[Compiler le projet](#build) | [Signaler un problème](https://github.com/0XLUC4/MailBox/issues/new)

<a id="zh-cn"></a>

## 简体中文

Mailbox 是一款使用 Rust 和 [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) 开发的原生桌面应用，集邮件、日历、联系人和任务于一体。你可以离线阅读已下载的邮件，给邮件添加标记以创建任务，也可以直接在收件箱中接受会议邀请。

### 安装并连接账户

在[下载页面](https://github.com/0XLUC4/MailBox/releases/latest)选择适合你电脑的文件。文件名中的 `X.Y.Z` 代表版本号。

| 系统 | 文件 | 首次启动 |
| :--- | :--- | :--- |
| Windows x64 | `Mailbox-X.Y.Z-windows-x64.exe` | 将文件保存到有写入权限的文件夹，双击运行。 |
| macOS Apple Silicon | `Mailbox-X.Y.Z-macos-arm64.dmg` | 打开磁盘映像，将 Mailbox 复制到“应用程序”文件夹。此应用尚未通过 Apple 公证。 |
| Linux x64 | `Mailbox-X.Y.Z-linux-x64.tar.gz` | 解压后，在解压目录中运行 `./mailbox/mailbox`。 |

1. 选择**添加账户**，输入电子邮件地址。Mailbox 会自动查找 IMAP 和 SMTP 服务器设置。
2. 按照邮箱服务商提供的方式登录。如果服务商要求使用应用专用密码，请在 Mailbox 中输入该密码。
3. 如果当前界面为英文，请打开 **Settings > Language**，选择**简体中文**。你可以在**设置 > 关于**中查看当前版本。

### 常用操作

| 操作 | 使用方法 |
| :--- | :--- |
| 搜索邮件 | 按 `Ctrl+E`，输入 `from:alex@example.org has:attachment`，再按回车。使用上下方向键选择搜索建议。 |
| 阅读会话 | 点击发件人上方的邮件数量，查看会话中的其他回复。 |
| 写信和回复 | 按 `Ctrl+N` 新建邮件，按 `Ctrl+R` 回复。草稿会自动保存。发送后五秒内点击**撤销**即可重新打开草稿。 |
| 整理收件箱 | 使用规则、类别和稍后提醒。按住 Shift 并使用上下方向键可扩大或缩小选择范围。 |
| 立即同步 | 按 `F9` 或选择**开始 > 全部发送和接收**。 |
| 管理日历和联系人 | 连接 CalDAV 和 CardDAV 账户，或导入和导出 `.ics` 日历文件与 `.vcf` 联系人文件。 |
| 预览附件 | 图片、文本、Word 文档以及（在 Windows 上）PDF 首页会显示在邮件上方。点击预览即可打开文件。 |
| 更换应用图标 | 在 Windows 上，前往**设置 > 外观 > 应用图标**选择颜色。 |

在 macOS 上使用上述快捷键时，请将 Ctrl 换成 Command。

**存储与隐私**。已下载的邮件保存在本地 SQLite 数据库中，密码由系统凭据管理器保存。未经允许，Mailbox 不会加载远程图片。Windows 和 macOS 使用系统网页引擎显示 HTML 邮件。Linux 使用原生阅读器，目前支持部分 CSS 样式，复杂邮件的排版可能有所不同。

**自动更新**。安装版会在启动时检查更新。如果检查超过三秒，Mailbox 会直接打开，并在下次启动时重试。如果及时检测到新版本，Mailbox 会在安装和重启前核对文件大小及 SHA-256 校验值。应用需要对安装目录有写入权限。

[从源码构建](#build) | [报告问题](https://github.com/0XLUC4/MailBox/issues/new)

<a id="build"></a>

## Development / Développement / 开发

[Stable Rust](https://rustup.rs) | [Linux dependencies](.github/workflows/release.yml) | [Architecture](ARCHITECTURE.md) | [Release guide](docs/RELEASING.md)

| Command | English | Français | 简体中文 |
| :--- | :--- | :--- | :--- |
| `cargo run -p mailbox` | Start Mailbox | Lancer Mailbox | 启动应用 |
| `cargo run -p mailbox -- --data ./test.db` | Use a separate database | Utiliser une base distincte | 使用独立数据库 |
| `cargo test --workspace` | Run the tests | Exécuter les tests | 运行测试 |
| `cargo build --release -p mailbox` | Build a release binary | Compiler en mode release | 构建发布版 |

| Path | English | Français | 简体中文 |
| :--- | :--- | :--- | :--- |
| [apps/mailbox](apps/mailbox) | Application entry point | Point d’entrée | 应用入口 |
| [crates/core](crates/core) | SQLite, data model and undo | SQLite, modèle de données et annulation | SQLite、数据模型与撤销 |
| [crates/sync](crates/sync) | Email, calendar and contact sync | Synchronisation des e-mails, calendriers et contacts | 邮件、日历和联系人同步 |
| [crates/ui](crates/ui) | GPUI interface | Interface GPUI | GPUI 界面 |
| [crates/updater](crates/updater) | Updates | Mises à jour | 自动更新 |
| [crates/devserver](crates/devserver) | Local IMAP and SMTP test server | Serveur de test IMAP et SMTP local | 本地 IMAP 和 SMTP 测试服务器 |
| [assets](assets) | Icons | Icônes | 图标 |
