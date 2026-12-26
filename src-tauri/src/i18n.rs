//! User-interface language. Portuguese (Brazil) is the source language: every
//! user-visible string in the code is written in Portuguese, and `tr` looks the
//! text up in the English or Spanish table when that language is selected. A
//! Spanish string with no entry falls back to English, and one with no English
//! entry is shown as written, so a missing translation can never blank the UI
//! (and `every_literal_has_an_english_entry` / `spanish_covers_every_english_entry`
//! fail the tests).
//!
//! The language lives in `settings.json` (`language`); `set` mirrors it into a
//! process-wide atomic so lookups never touch the disk.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    PtBr,
    En,
    Es,
    Ar,
    Id,
    Tr,
    Pl,
}

pub const PT_BR: &str = "pt-BR";
pub const EN: &str = "en";
pub const ES: &str = "es";
pub const AR: &str = "ar";
pub const ID: &str = "id";
pub const TR: &str = "tr";
pub const PL: &str = "pl";

impl Lang {
    /// `pt`, `pt-BR`, `pt_PT.UTF-8`... mean Portuguese; `es`, `es-CL`,
    /// `es_ES.UTF-8`... mean Spanish; `ar`, `ar-EG`... mean Arabic; `id`,
    /// `id_ID.UTF-8`... mean Indonesian; `tr`, `tr-TR`, `tr_TR.UTF-8`... mean
    /// Turkish; `pl`, `pl-PL`, `pl_PL.UTF-8`... mean Polish; anything else,
    /// including an empty or unknown code, means English.
    pub fn from_code(code: &str) -> Lang {
        let code = code.trim().to_ascii_lowercase();
        let is = |p: &str| {
            code == p
                || code
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with(['-', '_']))
        };
        if is("pt") {
            Lang::PtBr
        } else if is("es") {
            Lang::Es
        } else if is("ar") {
            Lang::Ar
        } else if is("id") {
            Lang::Id
        } else if is("tr") {
            Lang::Tr
        } else if is("pl") {
            Lang::Pl
        } else {
            Lang::En
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::PtBr => PT_BR,
            Lang::En => EN,
            Lang::Es => ES,
            Lang::Ar => AR,
            Lang::Id => ID,
            Lang::Tr => TR,
            Lang::Pl => PL,
        }
    }
}

/// Normalise any stored value to one of the supported codes.
pub fn sanitize_code(code: &str) -> String {
    Lang::from_code(code).code().to_string()
}

/// Default for a fresh install or a settings.json written before the language
/// setting existed: Portuguese, Spanish, Arabic, Indonesian, Turkish or Polish
/// when the operating system is set to one of them, English otherwise. Existing
/// users keep the language they had (English).
pub fn system_default() -> &'static str {
    Lang::from_code(&os_locale()).code()
}

#[cfg(windows)]
fn os_locale() -> String {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    // LOCALE_NAME_MAX_LENGTH
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 1 {
        String::from_utf16_lossy(&buf[..(n as usize - 1)])
    } else {
        String::new()
    }
}

#[cfg(target_os = "macos")]
fn os_locale() -> String {
    // Apps started from Finder or the Dock get no LANG; ask the user defaults.
    std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLocale"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(env_locale)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn os_locale() -> String {
    env_locale()
}

#[cfg(not(windows))]
fn env_locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .unwrap_or_default()
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        x if x == Lang::En as u8 => Lang::En,
        x if x == Lang::Es as u8 => Lang::Es,
        x if x == Lang::Ar as u8 => Lang::Ar,
        x if x == Lang::Id as u8 => Lang::Id,
        x if x == Lang::Tr as u8 => Lang::Tr,
        x if x == Lang::Pl as u8 => Lang::Pl,
        _ => Lang::PtBr,
    }
}

fn english(s: &str) -> Option<&'static str> {
    EN_TABLE.iter().find(|(pt, _)| *pt == s).map(|(_, en)| *en)
}

fn spanish(s: &str) -> Option<&'static str> {
    ES_TABLE.iter().find(|(pt, _)| *pt == s).map(|(_, es)| *es)
}

fn arabic(s: &str) -> Option<&'static str> {
    AR_TABLE.iter().find(|(pt, _)| *pt == s).map(|(_, v)| *v)
}

fn indonesian(s: &str) -> Option<&'static str> {
    ID_TABLE.iter().find(|(pt, _)| *pt == s).map(|(_, v)| *v)
}

fn turkish(s: &str) -> Option<&'static str> {
    TR_TABLE.iter().find(|(pt, _)| *pt == s).map(|(_, v)| *v)
}

fn polish(s: &str) -> Option<&'static str> {
    PL_TABLE.iter().find(|(pt, _)| *pt == s).map(|(_, v)| *v)
}

/// Translate a Portuguese source string into the current language.
pub fn tr(s: &str) -> Cow<'_, str> {
    tr_in(current(), s)
}

pub fn tr_in(lang: Lang, s: &str) -> Cow<'_, str> {
    match lang {
        Lang::PtBr => Cow::Borrowed(s),
        Lang::En => english(s).map_or(Cow::Borrowed(s), Cow::Borrowed),
        Lang::Es => spanish(s)
            .or_else(|| english(s))
            .map_or(Cow::Borrowed(s), Cow::Borrowed),
        Lang::Ar => arabic(s)
            .or_else(|| english(s))
            .map_or(Cow::Borrowed(s), Cow::Borrowed),
        Lang::Id => indonesian(s)
            .or_else(|| english(s))
            .map_or(Cow::Borrowed(s), Cow::Borrowed),
        Lang::Tr => turkish(s)
            .or_else(|| english(s))
            .map_or(Cow::Borrowed(s), Cow::Borrowed),
        Lang::Pl => polish(s)
            .or_else(|| english(s))
            .map_or(Cow::Borrowed(s), Cow::Borrowed),
    }
}

/// Translate a pattern containing `{0}`, `{1}`... placeholders, then fill them.
pub fn trf(pattern: &str, args: &[&dyn std::fmt::Display]) -> String {
    trf_in(current(), pattern, args)
}

pub fn trf_in(lang: Lang, pattern: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = tr_in(lang, pattern).into_owned();
    for (i, a) in args.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), &a.to_string());
    }
    out
}

/// Re-apply the language everywhere it is already on screen: open pages, the
/// tray menu and tooltip, the native window menus and the settings title.
pub fn refresh(app: &tauri::AppHandle) {
    use tauri::Manager;
    for (_, wv) in app.webviews() {
        let _ = wv.eval(switch_script());
    }
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.set_title(&tr("whatRust — Configurações"));
    }
    crate::tray::rebuild_menu(app);
    let total = app
        .try_state::<crate::accounts::UnreadMap>()
        .map(|m| crate::accounts::aggregate_unread(&crate::lock::guard(&m)))
        .unwrap_or(0);
    crate::tray::update_badge(app, total);
    #[cfg(windows)]
    crate::sessions::refresh_menus(app);
    #[cfg(target_os = "macos")]
    let _ = crate::tray::refresh_app_menu(app);
}

/// Script run in every local page before its own scripts: tells `i18n.js` the
/// language to start in.
pub fn init_script() -> String {
    format!("window.__WR_LANG={:?};", current().code())
}

/// Script that switches an already-open page.
pub fn switch_script() -> String {
    format!(
        "window.__WR_LANG={:?};window.I18n&&I18n.setLang({:?});window.__wrRelang&&window.__wrRelang();",
        current().code(),
        current().code()
    )
}

/// English text for each Portuguese source string. Placeholders are `{0}`, `{1}`.
static EN_TABLE: &[(&str, &str)] = &[
    // download folder and app icon
    ("A pasta não existe.", "The folder does not exist."),
    ("Não é possível gravar nessa pasta.", "That folder is not writable."),
    ("Todos os arquivos", "All files"),
    ("Salvar arquivo", "Save file"),
    ("Pasta de downloads", "Download folder"),
    ("Som do aviso", "Alert sound"),
    ("Áudio", "Audio"),
    ("Esse arquivo de som não pode ser usado.", "That sound file cannot be used."),
    ("Salvar backup do whatRust", "Save whatRust backup"),
    ("Restaurar backup do whatRust", "Restore whatRust backup"),
    ("Este arquivo não é um backup do whatRust.", "This file is not a whatRust backup."),
    ("Este backup foi criado por uma versão mais nova do whatRust. Atualize o aplicativo e tente novamente.", "This backup was created by a newer version of whatRust. Update the app and try again."),
    ("O backup foi criado por uma versão anterior do whatRust; configurações ausentes receberam os padrões atuais.", "This backup was created by an older version of whatRust; missing settings were set to the current defaults."),
    ("Opções exclusivas do macOS foram ignoradas neste sistema.", "macOS-only options were ignored on this system."),
    ("O modo somente barra de menus exige macOS 14 ou superior e foi desativado.", "Menu-bar-only mode requires macOS 14 or newer and was disabled."),
    ("O modo de janela única exige macOS 14 ou superior e foi desativado.", "Single-window mode requires macOS 14 or newer and was disabled."),
    ("O proxy exige macOS 14 (Sonoma) ou superior e foi desativado no backup restaurado.", "The proxy requires macOS 14 (Sonoma) or newer and was disabled in the restored backup."),
    ("Contas novas foram ignoradas: várias contas exigem macOS 14 ou superior.", "New accounts were skipped: multiple accounts require macOS 14 or newer."),
    ("Ícone do aplicativo", "App icon"),
    ("A imagem tem mais de 5 MB.", "The image is larger than 5 MB."),
    ("O arquivo não é uma imagem PNG.", "The file is not a PNG image."),
    ("A imagem precisa ser quadrada.", "The image must be square."),
    ("A imagem é grande demais (máximo {0} px).", "The image is too large (maximum {0} px)."),
    ("A imagem é pequena demais (mínimo {0} px).", "The image is too small (minimum {0} px)."),
    ("Não foi possível ler a imagem PNG.", "The PNG image could not be read."),
    // accounts
    ("Não é possível remover a última conta.", "The last account cannot be removed."),
    ("Conta não encontrada: {0}", "Account not found: {0}"),
    ("Conta não encontrada", "Account not found"),
    ("A ordem deve conter todas as contas uma única vez", "The order must contain every account exactly once"),
    ("Conta não está aberta", "The account is not open"),
    ("{0}; e não foi possível restaurar a conta: {1}", "{0}; and the account could not be restored: {1}"),
    // lock / password
    ("As senhas não coincidem.", "The passwords do not match."),
    ("A senha deve ter pelo menos {0} caracteres.", "The password must be at least {0} characters long."),
    ("O bloqueio já está ativado.", "The lock is already on."),
    ("O bloqueio não está ativado.", "The lock is not on."),
    ("A senha atual está incorreta.", "The current password is incorrect."),
    ("Defina uma senha de bloqueio primeiro.", "Set a lock password first."),
    ("A autenticação biométrica não está disponível neste dispositivo.", "Biometric authentication is not available on this device."),
    ("Ativar desbloqueio por biometria no whatRust", "Turn on biometric unlock in whatRust"),
    ("Desbloquear o whatRust", "Unlock whatRust"),
    ("Não foi possível confirmar a biometria.", "Biometrics could not be confirmed."),
    ("O desbloqueio por biometria não está ativado.", "Biometric unlock is not on."),
    ("O tempo para confirmar a biometria terminou.", "Time to confirm biometrics ran out."),
    ("A redefinição precisa ser confirmada.", "The reset must be confirmed."),
    ("Endereço do proxy inválido. Use um nome de host ou um endereço IP, sem http://, usuário ou senha.", "Invalid proxy address. Use a host name or an IP address, without http://, user name or password."),
    ("Tipo de proxy inválido.", "Invalid proxy type."),
    ("A porta do proxy deve estar entre 1 e 65535.", "The proxy port must be between 1 and 65535."),
    ("Endereço do proxy inválido.", "Invalid proxy address."),
    ("O proxy exige macOS 14 (Sonoma) ou superior. Desative o proxy nas configurações.", "The proxy needs macOS 14 (Sonoma) or later. Turn the proxy off in settings."),
    ("O proxy exige macOS 14 (Sonoma) ou superior.", "The proxy needs macOS 14 (Sonoma) or later."),
    ("Não foi possível concluir a redefinição. Feche outras instâncias do whatRust e tente novamente.", "The reset could not be completed. Close other instances of whatRust and try again."),
    ("whatRust — Bloqueado", "whatRust — Locked"),
    // downloads / files
    ("Download não encontrado", "Download not found"),
    ("Download concluído", "Download complete"),
    ("Falha no download", "Download failed"),
    ("{0} — salvo no local escolhido.", "{0} — saved to the chosen location."),
    ("Arquivo salvo no local escolhido.", "File saved to the chosen location."),
    ("Não foi possível baixar o arquivo. Tente novamente.", "The file could not be downloaded. Try again."),
    ("Não foi possível abrir o link", "Could not open the link"),
    ("Não foi possível iniciar o navegador. Copie o link e abra-o no navegador.", "Could not start the browser. Copy the link and open it in your browser."),
    ("Não foi possível abrir o arquivo", "Could not open the file"),
    ("Abra o arquivo pela pasta em que ele foi salvo.", "Open the file from the folder where it was saved."),
    // drag and drop
    ("Nenhum arquivo foi anexado", "No file was attached"),
    ("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).", "This item cannot be dragged directly. Drag the file from File Explorer or use the attach button (+)."),
    ("Arquivos não anexados", "Files not attached"),
    ("Não foi possível processar os arquivos. Tente novamente.", "The files could not be processed. Try again."),
    ("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.", "The files could not be sent to WhatsApp. Try again."),
    ("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.", "WhatsApp was not ready to receive the files. Try again."),
    ("Imagem não colada", "Image not pasted"),
    ("A imagem da área de transferência é grande demais. Salve-a e anexe o arquivo.", "The clipboard image is too large. Save it and attach the file."),
    ("Alguns arquivos não foram anexados", "Some files were not attached"),
    ("arquivo", "file"),
    ("arquivos", "files"),
    ("{0} {1} acima do limite de 500 MB", "{0} {1} over the 500 MB limit"),
    ("{0} {1} acima do total de 500 MB por envio", "{0} {1} over the 500 MB total per upload"),
    ("{0} {1} acima do limite de 200 arquivos", "{0} {1} over the limit of 200 files"),
    ("pastas ou arquivos especiais: {0}", "folders or special files: {0}"),
    ("{0} {1} sem permissão de leitura", "{0} {1} without read permission"),
    ("{0} {1} alterados durante a leitura", "{0} {1} changed while reading"),
    ("Não anexados: {0}.", "Not attached: {0}."),
    // notifications
    ("Nova mensagem", "New message"),
    ("Você tem uma nova mensagem.", "You have a new message."),
    ("Você tem novas mensagens em {0} conversas.", "You have new messages in {0} chats."),
    ("Você recebeu uma mensagem no WhatsApp.", "You received a message on WhatsApp."),
    ("Teste do whatRust", "whatRust test"),
    ("Se você está vendo este aviso, o Windows exibiu o teste.", "If you can see this notice, Windows displayed the test."),
    ("Ative as notificações antes do teste.", "Turn on notifications before the test."),
    ("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.", "Test requested. Check the banner and the Windows notification center; acceptance does not confirm it was shown."),
    ("Não foi possível abrir as configurações do Windows", "Could not open the Windows settings"),
    ("Disponível no Windows", "Available on Windows"),
    // settings side effects
    ("Não foi possível atualizar a inicialização automática: {0}", "Could not update automatic startup: {0}"),
    ("Não foi possível registrar o atalho (ele pode estar em uso): {0}", "Could not register the shortcut (it may be in use): {0}"),
    ("O atalho para desfocar não pode ser igual ao atalho de mostrar/ocultar: {0}", "The blur shortcut can't be the same as the show/hide shortcut: {0}"),
    // tray and menus
    ("Contas…", "Accounts…"),
    ("Contas", "Accounts"),
    ("Configurações", "Settings"),
    ("Recarregar", "Reload"),
    ("Sair", "Quit"),
    ("Bloquear agora", "Lock now"),
    ("Bloquear", "Lock"),
    ("{0} conversas não lidas — WhatsApp", "{0} unread chats — WhatsApp"),
    ("Configurações do whatRust", "whatRust settings"),
    ("Voltar ao WhatsApp", "Back to WhatsApp"),
    ("Desfoque de privacidade…", "Privacy blur…"),
    ("Recarregar conta", "Reload account"),
    ("Sair do whatRust", "Quit whatRust"),
    // updates
    ("Instalador do Windows (NSIS)", "Windows installer (NSIS)"),
    ("Instalador do Windows (MSI)", "Windows installer (MSI)"),
    ("Aplicativo do macOS", "macOS app"),
    ("Compilado do código-fonte", "Built from source"),
    ("Outro tipo de instalação", "Other install type"),
    ("Compilado do código-fonte: atualize o código e compile de novo, ou instale uma versão publicada.", "Built from source: pull the latest code and rebuild, or install a published release."),
    ("Esta instalação não pode ser atualizada pelo whatRust. Baixe a nova versão na página de lançamentos ou use o gerenciador de pacotes.", "whatRust cannot update this installation. Download the new version from the releases page or use your package manager."),
    ("Proxy inválido: {0}", "Invalid proxy: {0}"),
    ("Falha de rede: {0}", "Network error: {0}"),
    ("Resposta inesperada do GitHub: {0}", "Unexpected answer from GitHub: {0}"),
    ("Não foi possível carregar as issues.", "Could not load the issues."),
    ("Nenhuma versão publicada encontrada.", "No published release found."),
    ("Download interrompido: {0}", "Download interrupted: {0}"),
    ("Download incompleto ({0} de {1} bytes).", "Download incomplete ({0} of {1} bytes)."),
    ("Esta versão não tem o arquivo SHA256SUMS; nada foi alterado.", "This release has no SHA256SUMS file; nothing was changed."),
    ("O SHA256SUMS não lista {0}; nada foi alterado.", "SHA256SUMS does not list {0}; nothing was changed."),
    ("Esta versão não tem um arquivo para o seu tipo de instalação ({0}).", "This release has no file for your install type ({0})."),
    ("Caminho do AppImage inválido.", "Invalid AppImage path."),
    ("Caminho do aplicativo inválido.", "Invalid app path."),
    ("O endereço do arquivo não pertence às versões oficiais do whatRust.", "The file address is not one of the official whatRust releases."),
    ("Não foi possível criar uma pasta temporária: {0}", "Could not create a temporary folder: {0}"),
    ("{0} está danificado (a soma de verificação não confere); nada foi alterado.", "{0} is damaged (the checksum does not match); nothing was changed."),
    ("Não foi possível substituir {0}: {1}", "Could not replace {0}: {1}"),
    ("Não foi possível instalar a nova versão: {0}{1}", "Could not install the new version: {0}{1}"),
    ("Não foi possível descompactar a atualização.", "Could not unpack the update."),
    ("A atualização não contém um aplicativo.", "The update does not contain an app."),
    ("A atualização não contém um aplicativo válido.", "The update does not contain a valid app."),
    ("A instalação foi cancelada.", "The installation was cancelled."),
    ("O dpkg não conseguiu instalar o pacote ({0}).", "dpkg could not install the package ({0})."),
    ("O Flatpak não conseguiu instalar a atualização ({0}). O pacote verificado está em {1}; instale com: flatpak install {2} --reinstall {1}", "Flatpak could not install the update ({0}). The verified bundle is at {1}; install it with: flatpak install {2} --reinstall {1}"),
    ("O pkexec não foi encontrado. O pacote verificado está em {0}; instale com: sudo dpkg -i {0}", "pkexec was not found. The verified package is at {0}; install it with: sudo dpkg -i {0}"),
    ("Não foi possível iniciar o instalador: {0}", "Could not start the installer: {0}"),
    ("whatRust {0} está disponível", "whatRust {0} is available"),
    ("Abra Configurações → Atualizações para ver as novidades e instalar.", "Open Settings → Updates to see what's new and install it."),
    ("whatRust {0} foi instalado", "whatRust {0} was installed"),
    ("Reinicie o whatRust para usar a nova versão (Configurações → Atualizações).", "Restart whatRust to use the new version (Settings → Updates)."),
    ("whatRust {0} está pronto para instalar", "whatRust {0} is ready to install"),
    ("Abra Configurações → Atualizações e clique em Reiniciar e instalar.", "Open Settings → Updates and click Restart and install."),
    ("Não há atualização instalada para reiniciar.", "There is no installed update to restart into."),
    ("Não foi possível reiniciar o whatRust. Abra-o manualmente.", "Could not restart whatRust. Please open it yourself."),
    ("Atualizar para {0}", "Update to {0}"),
    // window titles
    ("whatRust — Configurações", "whatRust — Settings"),
    ("whatRust — Conta destacada", "whatRust — Detached account"),
    ("Abrir", "Open"),
];

/// Spanish text for each Portuguese source string (same keys as `EN_TABLE`).
/// A key missing here falls back to English.
static ES_TABLE: &[(&str, &str)] = &[
    ("A pasta não existe.", "La carpeta no existe."),
    ("Não é possível gravar nessa pasta.", "No se puede escribir en esa carpeta."),
    ("Todos os arquivos", "Todos los archivos"),
    ("Salvar arquivo", "Guardar archivo"),
    ("Pasta de downloads", "Carpeta de descargas"),
    ("Som do aviso", "Sonido del aviso"),
    ("Áudio", "Audio"),
    ("Esse arquivo de som não pode ser usado.", "Ese archivo de sonido no se puede usar."),
    ("Salvar backup do whatRust", "Guardar copia de seguridad de whatRust"),
    ("Restaurar backup do whatRust", "Restaurar copia de seguridad de whatRust"),
    ("Este arquivo não é um backup do whatRust.", "Este archivo no es una copia de seguridad de whatRust."),
    ("Este backup foi criado por uma versão mais nova do whatRust. Atualize o aplicativo e tente novamente.", "Esta copia de seguridad fue creada por una versión más reciente de whatRust. Actualiza la aplicación e inténtalo de nuevo."),
    ("O backup foi criado por uma versão anterior do whatRust; configurações ausentes receberam os padrões atuais.", "La copia de seguridad fue creada por una versión anterior de whatRust; las opciones ausentes recibieron los valores predeterminados actuales."),
    ("Opções exclusivas do macOS foram ignoradas neste sistema.", "Las opciones exclusivas de macOS se ignoraron en este sistema."),
    ("O modo somente barra de menus exige macOS 14 ou superior e foi desativado.", "El modo de solo barra de menús requiere macOS 14 o superior y se desactivó."),
    ("O modo de janela única exige macOS 14 ou superior e foi desativado.", "El modo de ventana única requiere macOS 14 o superior y se desactivó."),
    ("O proxy exige macOS 14 (Sonoma) ou superior e foi desativado no backup restaurado.", "El proxy requiere macOS 14 (Sonoma) o superior y se desactivó en la copia restaurada."),
    ("Contas novas foram ignoradas: várias contas exigem macOS 14 ou superior.", "Se omitieron las cuentas nuevas: varias cuentas requieren macOS 14 o superior."),
    ("Ícone do aplicativo", "Icono de la aplicación"),
    ("A imagem tem mais de 5 MB.", "La imagen pesa más de 5 MB."),
    ("O arquivo não é uma imagem PNG.", "El archivo no es una imagen PNG."),
    ("A imagem precisa ser quadrada.", "La imagen debe ser cuadrada."),
    ("A imagem é grande demais (máximo {0} px).", "La imagen es demasiado grande (máximo {0} px)."),
    ("A imagem é pequena demais (mínimo {0} px).", "La imagen es demasiado pequeña (mínimo {0} px)."),
    ("Não foi possível ler a imagem PNG.", "No se pudo leer la imagen PNG."),
    ("Não é possível remover a última conta.", "No se puede eliminar la última cuenta."),
    ("Conta não encontrada: {0}", "Cuenta no encontrada: {0}"),
    ("Conta não encontrada", "Cuenta no encontrada"),
    ("A ordem deve conter todas as contas uma única vez", "El orden debe incluir todas las cuentas una sola vez"),
    ("Conta não está aberta", "La cuenta no está abierta"),
    ("{0}; e não foi possível restaurar a conta: {1}", "{0}; y no se pudo restaurar la cuenta: {1}"),
    ("As senhas não coincidem.", "Las contraseñas no coinciden."),
    ("A senha deve ter pelo menos {0} caracteres.", "La contraseña debe tener al menos {0} caracteres."),
    ("O bloqueio já está ativado.", "El bloqueo ya está activado."),
    ("O bloqueio não está ativado.", "El bloqueo no está activado."),
    ("A senha atual está incorreta.", "La contraseña actual es incorrecta."),
    ("Defina uma senha de bloqueio primeiro.", "Primero define una contraseña de bloqueo."),
    ("A autenticação biométrica não está disponível neste dispositivo.", "La autenticación biométrica no está disponible en este dispositivo."),
    ("Ativar desbloqueio por biometria no whatRust", "Activar el desbloqueo biométrico en whatRust"),
    ("Desbloquear o whatRust", "Desbloquear whatRust"),
    ("Não foi possível confirmar a biometria.", "No se pudo confirmar la biometría."),
    ("O desbloqueio por biometria não está ativado.", "El desbloqueo biométrico no está activado."),
    ("O tempo para confirmar a biometria terminou.", "Se agotó el tiempo para confirmar la biometría."),
    ("A redefinição precisa ser confirmada.", "Hay que confirmar el restablecimiento."),
    ("Endereço do proxy inválido. Use um nome de host ou um endereço IP, sem http://, usuário ou senha.", "Dirección de proxy no válida. Usa un nombre de host o una dirección IP, sin http://, usuario ni contraseña."),
    ("Tipo de proxy inválido.", "Tipo de proxy no válido."),
    ("A porta do proxy deve estar entre 1 e 65535.", "El puerto del proxy debe estar entre 1 y 65535."),
    ("Endereço do proxy inválido.", "Dirección de proxy no válida."),
    ("O proxy exige macOS 14 (Sonoma) ou superior. Desative o proxy nas configurações.", "El proxy requiere macOS 14 (Sonoma) o posterior. Desactiva el proxy en la configuración."),
    ("O proxy exige macOS 14 (Sonoma) ou superior.", "El proxy requiere macOS 14 (Sonoma) o posterior."),
    ("Não foi possível concluir a redefinição. Feche outras instâncias do whatRust e tente novamente.", "No se pudo completar el restablecimiento. Cierra las otras instancias de whatRust e inténtalo de nuevo."),
    ("whatRust — Bloqueado", "whatRust — Bloqueado"),
    ("Download não encontrado", "Descarga no encontrada"),
    ("Download concluído", "Descarga completa"),
    ("Falha no download", "Error en la descarga"),
    ("{0} — salvo no local escolhido.", "{0} — guardado en la ubicación elegida."),
    ("Arquivo salvo no local escolhido.", "Archivo guardado en la ubicación elegida."),
    ("Não foi possível baixar o arquivo. Tente novamente.", "No se pudo descargar el archivo. Inténtalo de nuevo."),
    ("Não foi possível abrir o link", "No se pudo abrir el enlace"),
    ("Não foi possível iniciar o navegador. Copie o link e abra-o no navegador.", "No se pudo iniciar el navegador. Copia el enlace y ábrelo en el navegador."),
    ("Não foi possível abrir o arquivo", "No se pudo abrir el archivo"),
    ("Abra o arquivo pela pasta em que ele foi salvo.", "Abre el archivo desde la carpeta donde se guardó."),
    ("Nenhum arquivo foi anexado", "No se adjuntó ningún archivo"),
    ("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).", "No se puede arrastrar este elemento directamente. Arrastra el archivo desde el Explorador de archivos o usa el botón de adjuntar (+)."),
    ("Arquivos não anexados", "Archivos no adjuntados"),
    ("Não foi possível processar os arquivos. Tente novamente.", "No se pudieron procesar los archivos. Inténtalo de nuevo."),
    ("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.", "No se pudieron enviar los archivos a WhatsApp. Inténtalo de nuevo."),
    ("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.", "WhatsApp todavía no estaba listo para recibir los archivos. Inténtalo de nuevo."),
    ("Imagem não colada", "Imagen no pegada"),
    ("A imagem da área de transferência é grande demais. Salve-a e anexe o arquivo.", "La imagen del portapapeles es demasiado grande. Guárdala y adjunta el archivo."),
    ("Alguns arquivos não foram anexados", "Algunos archivos no se adjuntaron"),
    ("arquivo", "archivo"),
    ("arquivos", "archivos"),
    ("{0} {1} acima do limite de 500 MB", "{0} {1} por encima del límite de 500 MB"),
    ("{0} {1} acima do total de 500 MB por envio", "{0} {1} por encima del total de 500 MB por envío"),
    ("{0} {1} acima do limite de 200 arquivos", "{0} {1} por encima del límite de 200 archivos"),
    ("pastas ou arquivos especiais: {0}", "carpetas o archivos especiales: {0}"),
    ("{0} {1} sem permissão de leitura", "{0} {1} sin permiso de lectura"),
    ("{0} {1} alterados durante a leitura", "{0} {1} modificados durante la lectura"),
    ("Não anexados: {0}.", "No adjuntados: {0}."),
    ("Nova mensagem", "Mensaje nuevo"),
    ("Você tem uma nova mensagem.", "Tienes un mensaje nuevo."),
    ("Você tem novas mensagens em {0} conversas.", "Tienes mensajes nuevos en {0} chats."),
    ("Você recebeu uma mensagem no WhatsApp.", "Recibiste un mensaje en WhatsApp."),
    ("Teste do whatRust", "Prueba de whatRust"),
    ("Se você está vendo este aviso, o Windows exibiu o teste.", "Si ves este aviso, Windows mostró la prueba."),
    ("Ative as notificações antes do teste.", "Activa las notificaciones antes de la prueba."),
    ("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.", "Prueba solicitada. Revisa el banner y el centro de notificaciones de Windows; que se acepte no confirma que se haya mostrado."),
    ("Não foi possível abrir as configurações do Windows", "No se pudo abrir la configuración de Windows"),
    ("Disponível no Windows", "Disponible en Windows"),
    ("Não foi possível atualizar a inicialização automática: {0}", "No se pudo actualizar el inicio automático: {0}"),
    ("Não foi possível registrar o atalho (ele pode estar em uso): {0}", "No se pudo registrar el atajo (puede estar en uso): {0}"),
    ("O atalho para desfocar não pode ser igual ao atalho de mostrar/ocultar: {0}", "El atajo para desenfocar no puede ser igual al atajo para mostrar u ocultar: {0}"),
    ("Contas…", "Cuentas…"),
    ("Contas", "Cuentas"),
    ("Configurações", "Configuración"),
    ("Recarregar", "Recargar"),
    ("Sair", "Salir"),
    ("Bloquear agora", "Bloquear ahora"),
    ("Bloquear", "Bloquear"),
    ("{0} conversas não lidas — WhatsApp", "{0} chats sin leer — WhatsApp"),
    ("Configurações do whatRust", "Configuración de whatRust"),
    ("Voltar ao WhatsApp", "Volver a WhatsApp"),
    ("Desfoque de privacidade…", "Desenfoque de privacidad…"),
    ("Recarregar conta", "Recargar cuenta"),
    ("Sair do whatRust", "Salir de whatRust"),
    ("Instalador do Windows (NSIS)", "Instalador de Windows (NSIS)"),
    ("Instalador do Windows (MSI)", "Instalador de Windows (MSI)"),
    ("Aplicativo do macOS", "Aplicación de macOS"),
    ("Compilado do código-fonte", "Compilado desde el código fuente"),
    ("Outro tipo de instalação", "Otro tipo de instalación"),
    ("Compilado do código-fonte: atualize o código e compile de novo, ou instale uma versão publicada.", "Compilado desde el código fuente: actualiza el código y vuelve a compilar, o instala una versión publicada."),
    ("Esta instalação não pode ser atualizada pelo whatRust. Baixe a nova versão na página de lançamentos ou use o gerenciador de pacotes.", "whatRust no puede actualizar esta instalación. Descarga la nueva versión desde la página de versiones o usa tu gestor de paquetes."),
    ("Proxy inválido: {0}", "Proxy no válido: {0}"),
    ("Falha de rede: {0}", "Error de red: {0}"),
    ("Resposta inesperada do GitHub: {0}", "Respuesta inesperada de GitHub: {0}"),
    ("Não foi possível carregar as issues.", "No se pudieron cargar las incidencias."),
    ("Nenhuma versão publicada encontrada.", "No se encontró ninguna versión publicada."),
    ("Download interrompido: {0}", "Descarga interrumpida: {0}"),
    ("Download incompleto ({0} de {1} bytes).", "Descarga incompleta ({0} de {1} bytes)."),
    ("Esta versão não tem o arquivo SHA256SUMS; nada foi alterado.", "Esta versión no tiene el archivo SHA256SUMS; no se cambió nada."),
    ("O SHA256SUMS não lista {0}; nada foi alterado.", "SHA256SUMS no incluye {0}; no se cambió nada."),
    ("Esta versão não tem um arquivo para o seu tipo de instalação ({0}).", "Esta versión no tiene un archivo para tu tipo de instalación ({0})."),
    ("Caminho do AppImage inválido.", "Ruta de AppImage no válida."),
    ("Caminho do aplicativo inválido.", "Ruta de la aplicación no válida."),
    ("O endereço do arquivo não pertence às versões oficiais do whatRust.", "La dirección del archivo no pertenece a las versiones oficiales de whatRust."),
    ("Não foi possível criar uma pasta temporária: {0}", "No se pudo crear una carpeta temporal: {0}"),
    ("{0} está danificado (a soma de verificação não confere); nada foi alterado.", "{0} está dañado (la suma de verificación no coincide); no se cambió nada."),
    ("Não foi possível substituir {0}: {1}", "No se pudo reemplazar {0}: {1}"),
    ("Não foi possível instalar a nova versão: {0}{1}", "No se pudo instalar la nueva versión: {0}{1}"),
    ("Não foi possível descompactar a atualização.", "No se pudo descomprimir la actualización."),
    ("A atualização não contém um aplicativo.", "La actualización no contiene una aplicación."),
    ("A atualização não contém um aplicativo válido.", "La actualización no contiene una aplicación válida."),
    ("A instalação foi cancelada.", "Se canceló la instalación."),
    ("O dpkg não conseguiu instalar o pacote ({0}).", "dpkg no pudo instalar el paquete ({0})."),
    ("O Flatpak não conseguiu instalar a atualização ({0}). O pacote verificado está em {1}; instale com: flatpak install {2} --reinstall {1}", "Flatpak no pudo instalar la actualización ({0}). El paquete verificado está en {1}; instálalo con: flatpak install {2} --reinstall {1}"),
    ("O pkexec não foi encontrado. O pacote verificado está em {0}; instale com: sudo dpkg -i {0}", "No se encontró pkexec. El paquete verificado está en {0}; instálalo con: sudo dpkg -i {0}"),
    ("Não foi possível iniciar o instalador: {0}", "No se pudo iniciar el instalador: {0}"),
    ("whatRust {0} está disponível", "whatRust {0} está disponible"),
    ("Abra Configurações → Atualizações para ver as novidades e instalar.", "Abre Configuración → Actualizaciones para ver las novedades e instalarla."),
    ("whatRust {0} foi instalado", "whatRust {0} se instaló"),
    ("Reinicie o whatRust para usar a nova versão (Configurações → Atualizações).", "Reinicia whatRust para usar la nueva versión (Configuración → Actualizaciones)."),
    ("whatRust {0} está pronto para instalar", "whatRust {0} está listo para instalar"),
    ("Abra Configurações → Atualizações e clique em Reiniciar e instalar.", "Abre Configuración → Actualizaciones y haz clic en Reiniciar e instalar."),
    ("Não há atualização instalada para reiniciar.", "No hay ninguna actualización instalada para reiniciar."),
    ("Não foi possível reiniciar o whatRust. Abra-o manualmente.", "No se pudo reiniciar whatRust. Ábrelo manualmente."),
    ("Atualizar para {0}", "Actualizar a {0}"),
    ("whatRust — Configurações", "whatRust — Configuración"),
    ("whatRust — Conta destacada", "whatRust — Cuenta separada"),
    ("Abrir", "Abrir"),
];

/// Arabic text for each Portuguese source string. A key missing here falls back to English.
static AR_TABLE: &[(&str, &str)] = &[
    ("A pasta não existe.", "المجلد غير موجود."),
    ("Não é possível gravar nessa pasta.", "لا يمكن الكتابة في هذا المجلد."),
    ("Todos os arquivos", "كل الملفات"),
    ("Salvar arquivo", "حفظ الملف"),
    ("Pasta de downloads", "مجلد التنزيلات"),
    ("Som do aviso", "صوت التنبيه"),
    ("Áudio", "صوت"),
    ("Esse arquivo de som não pode ser usado.", "لا يمكن استخدام ملف الصوت هذا."),
    ("Salvar backup do whatRust", "حفظ نسخة whatRust الاحتياطية"),
    ("Restaurar backup do whatRust", "استعادة نسخة whatRust الاحتياطية"),
    ("Este arquivo não é um backup do whatRust.", "هذا الملف ليس نسخة احتياطية من whatRust."),
    ("Este backup foi criado por uma versão mais nova do whatRust. Atualize o aplicativo e tente novamente.", "تم إنشاء هذه النسخة الاحتياطية بواسطة إصدار أحدث من whatRust. حدّث التطبيق ثم حاول مرة أخرى."),
    ("O backup foi criado por uma versão anterior do whatRust; configurações ausentes receberam os padrões atuais.", "تم إنشاء النسخة الاحتياطية بواسطة إصدار أقدم من whatRust؛ وتم تعيين الإعدادات المفقودة إلى القيم الافتراضية الحالية."),
    ("Opções exclusivas do macOS foram ignoradas neste sistema.", "تم تجاهل الخيارات الخاصة بنظام macOS على هذا النظام."),
    ("O modo somente barra de menus exige macOS 14 ou superior e foi desativado.", "يتطلب وضع شريط القوائم فقط macOS 14 أو أحدث، وقد تم تعطيله."),
    ("O modo de janela única exige macOS 14 ou superior e foi desativado.", "يتطلب وضع النافذة الواحدة macOS 14 أو أحدث، وقد تم تعطيله."),
    ("O proxy exige macOS 14 (Sonoma) ou superior e foi desativado no backup restaurado.", "يتطلب الوكيل macOS 14 (Sonoma) أو أحدث، وقد تم تعطيله في النسخة الاحتياطية المستعادة."),
    ("Contas novas foram ignoradas: várias contas exigem macOS 14 ou superior.", "تم تجاهل الحسابات الجديدة: تتطلب الحسابات المتعددة macOS 14 أو أحدث."),
    ("Ícone do aplicativo", "أيقونة التطبيق"),
    ("A imagem tem mais de 5 MB.", "الصورة أكبر من 5 ميغابايت."),
    ("O arquivo não é uma imagem PNG.", "الملف ليس صورة PNG."),
    ("A imagem precisa ser quadrada.", "يجب أن تكون الصورة مربعة."),
    ("A imagem é grande demais (máximo {0} px).", "الصورة كبيرة جدًا (الحد الأقصى {0} بكسل)."),
    ("A imagem é pequena demais (mínimo {0} px).", "الصورة صغيرة جدًا (الحد الأدنى {0} بكسل)."),
    ("Não foi possível ler a imagem PNG.", "تعذّرت قراءة صورة PNG."),
    ("Não é possível remover a última conta.", "لا يمكن إزالة آخر حساب."),
    ("Conta não encontrada: {0}", "الحساب غير موجود: {0}"),
    ("Conta não encontrada", "الحساب غير موجود"),
    ("A ordem deve conter todas as contas uma única vez", "يجب أن يتضمن الترتيب كل حساب مرة واحدة بالضبط"),
    ("Conta não está aberta", "الحساب غير مفتوح"),
    ("{0}; e não foi possível restaurar a conta: {1}", "{0}؛ وتعذّرت استعادة الحساب: {1}"),
    ("As senhas não coincidem.", "كلمتا المرور غير متطابقتين."),
    ("A senha deve ter pelo menos {0} caracteres.", "يجب ألا تقل كلمة المرور عن {0} أحرف."),
    ("O bloqueio já está ativado.", "القفل مفعّل بالفعل."),
    ("O bloqueio não está ativado.", "القفل غير مفعّل."),
    ("A senha atual está incorreta.", "كلمة المرور الحالية غير صحيحة."),
    ("Defina uma senha de bloqueio primeiro.", "عيّن كلمة مرور للقفل أولًا."),
    ("A autenticação biométrica não está disponível neste dispositivo.", "المصادقة بالبصمة الحيوية غير متاحة على هذا الجهاز."),
    ("Ativar desbloqueio por biometria no whatRust", "تفعيل فتح القفل بالبصمة الحيوية في whatRust"),
    ("Desbloquear o whatRust", "فتح قفل whatRust"),
    ("Não foi possível confirmar a biometria.", "تعذّر تأكيد البصمة الحيوية."),
    ("O desbloqueio por biometria não está ativado.", "فتح القفل بالبصمة الحيوية غير مفعّل."),
    ("O tempo para confirmar a biometria terminou.", "انتهت مهلة تأكيد البصمة الحيوية."),
    ("A redefinição precisa ser confirmada.", "يجب تأكيد إعادة التعيين."),
    ("Endereço do proxy inválido. Use um nome de host ou um endereço IP, sem http://, usuário ou senha.", "عنوان البروكسي غير صالح. استخدم اسم مضيف أو عنوان IP، دون http:// أو اسم مستخدم أو كلمة مرور."),
    ("Tipo de proxy inválido.", "نوع البروكسي غير صالح."),
    ("A porta do proxy deve estar entre 1 e 65535.", "يجب أن يكون منفذ البروكسي بين 1 و65535."),
    ("Endereço do proxy inválido.", "عنوان البروكسي غير صالح."),
    ("O proxy exige macOS 14 (Sonoma) ou superior. Desative o proxy nas configurações.", "يتطلب البروكسي macOS 14 (Sonoma) أو أحدث. أوقف البروكسي في الإعدادات."),
    ("O proxy exige macOS 14 (Sonoma) ou superior.", "يتطلب البروكسي macOS 14 (Sonoma) أو أحدث."),
    ("Não foi possível concluir a redefinição. Feche outras instâncias do whatRust e tente novamente.", "تعذّر إكمال إعادة التعيين. أغلق النسخ الأخرى من whatRust وحاول مرة أخرى."),
    ("whatRust — Bloqueado", "whatRust — مقفل"),
    ("Download não encontrado", "التنزيل غير موجود"),
    ("Download concluído", "اكتمل التنزيل"),
    ("Falha no download", "فشل التنزيل"),
    ("{0} — salvo no local escolhido.", "{0} — حُفظ في الموقع المختار."),
    ("Arquivo salvo no local escolhido.", "حُفظ الملف في الموقع المختار."),
    ("Não foi possível baixar o arquivo. Tente novamente.", "تعذّر تنزيل الملف. حاول مرة أخرى."),
    ("Não foi possível abrir o link", "تعذّر فتح الرابط"),
    ("Não foi possível iniciar o navegador. Copie o link e abra-o no navegador.", "تعذّر تشغيل المتصفح. انسخ الرابط وافتحه في متصفحك."),
    ("Não foi possível abrir o arquivo", "تعذّر فتح الملف"),
    ("Abra o arquivo pela pasta em que ele foi salvo.", "افتح الملف من المجلد الذي حُفظ فيه."),
    ("Nenhum arquivo foi anexado", "لم يُرفق أي ملف"),
    ("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).", "لا يمكن سحب هذا العنصر مباشرة. اسحب الملف من مستكشف الملفات أو استخدم زر الإرفاق (+)."),
    ("Arquivos não anexados", "لم تُرفق الملفات"),
    ("Não foi possível processar os arquivos. Tente novamente.", "تعذّرت معالجة الملفات. حاول مرة أخرى."),
    ("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.", "تعذّر إرسال الملفات إلى WhatsApp. حاول مرة أخرى."),
    ("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.", "لم يكن WhatsApp جاهزًا لاستلام الملفات. حاول مرة أخرى."),
    ("Imagem não colada", "لم تُلصق الصورة"),
    ("A imagem da área de transferência é grande demais. Salve-a e anexe o arquivo.", "صورة الحافظة كبيرة جدًا. احفظها وأرفق الملف."),
    ("Alguns arquivos não foram anexados", "لم تُرفق بعض الملفات"),
    ("arquivo", "ملف"),
    ("arquivos", "ملفات"),
    ("{0} {1} acima do limite de 500 MB", "{0} {1} تتجاوز حد 500 ميغابايت"),
    ("{0} {1} acima do total de 500 MB por envio", "{0} {1} تتجاوز إجمالي 500 ميغابايت لكل رفع"),
    ("{0} {1} acima do limite de 200 arquivos", "{0} {1} تتجاوز حد 200 ملف"),
    ("pastas ou arquivos especiais: {0}", "مجلدات أو ملفات خاصة: {0}"),
    ("{0} {1} sem permissão de leitura", "{0} {1} بلا إذن قراءة"),
    ("{0} {1} alterados durante a leitura", "{0} {1} تغيّرت أثناء القراءة"),
    ("Não anexados: {0}.", "لم يُرفق: {0}."),
    ("Nova mensagem", "رسالة جديدة"),
    ("Você tem uma nova mensagem.", "لديك رسالة جديدة."),
    ("Você tem novas mensagens em {0} conversas.", "لديك رسائل جديدة في {0} محادثات."),
    ("Você recebeu uma mensagem no WhatsApp.", "وصلتك رسالة على WhatsApp."),
    ("Teste do whatRust", "اختبار whatRust"),
    ("Se você está vendo este aviso, o Windows exibiu o teste.", "إذا كنت ترى هذا الإشعار، فقد عرض Windows الاختبار."),
    ("Ative as notificações antes do teste.", "فعّل الإشعارات قبل الاختبار."),
    ("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.", "طُلب الاختبار. تحقق من الشعار ومركز إشعارات Windows؛ قبول الطلب لا يؤكد أنه عُرض."),
    ("Não foi possível abrir as configurações do Windows", "تعذّر فتح إعدادات Windows"),
    ("Disponível no Windows", "متاح على Windows"),
    ("Não foi possível atualizar a inicialização automática: {0}", "تعذّر تحديث التشغيل التلقائي: {0}"),
    ("Não foi possível registrar o atalho (ele pode estar em uso): {0}", "تعذّر تسجيل الاختصار (قد يكون قيد الاستخدام): {0}"),
    ("O atalho para desfocar não pode ser igual ao atalho de mostrar/ocultar: {0}", "لا يمكن أن يكون اختصار التمويه هو نفسه اختصار الإظهار/الإخفاء: {0}"),
    ("Contas…", "الحسابات…"),
    ("Contas", "الحسابات"),
    ("Configurações", "الإعدادات"),
    ("Recarregar", "إعادة تحميل"),
    ("Sair", "إنهاء"),
    ("Bloquear agora", "قفل الآن"),
    ("Bloquear", "قفل"),
    ("{0} conversas não lidas — WhatsApp", "{0} محادثات غير مقروءة — WhatsApp"),
    ("Configurações do whatRust", "إعدادات whatRust"),
    ("Voltar ao WhatsApp", "العودة إلى WhatsApp"),
    ("Desfoque de privacidade…", "تمويه الخصوصية…"),
    ("Recarregar conta", "إعادة تحميل الحساب"),
    ("Sair do whatRust", "إنهاء whatRust"),
    ("Instalador do Windows (NSIS)", "مثبّت Windows (NSIS)"),
    ("Instalador do Windows (MSI)", "مثبّت Windows (MSI)"),
    ("Aplicativo do macOS", "تطبيق macOS"),
    ("Compilado do código-fonte", "مبني من المصدر"),
    ("Outro tipo de instalação", "نوع تثبيت آخر"),
    ("Compilado do código-fonte: atualize o código e compile de novo, ou instale uma versão publicada.", "مبني من المصدر: اسحب أحدث شيفرة وأعد البناء، أو ثبّت إصدارًا منشورًا."),
    ("Esta instalação não pode ser atualizada pelo whatRust. Baixe a nova versão na página de lançamentos ou use o gerenciador de pacotes.", "لا يستطيع whatRust تحديث هذا التثبيت. نزّل الإصدار الجديد من صفحة الإصدارات أو استخدم مدير الحزم."),
    ("Proxy inválido: {0}", "بروكسي غير صالح: {0}"),
    ("Falha de rede: {0}", "خطأ في الشبكة: {0}"),
    ("Resposta inesperada do GitHub: {0}", "ردّ غير متوقع من GitHub: {0}"),
    ("Não foi possível carregar as issues.", "تعذّر تحميل المشكلات."),
    ("Nenhuma versão publicada encontrada.", "لم يُعثر على إصدار منشور."),
    ("Download interrompido: {0}", "انقطع التنزيل: {0}"),
    ("Download incompleto ({0} de {1} bytes).", "التنزيل غير مكتمل ({0} من {1} بايت)."),
    ("Esta versão não tem o arquivo SHA256SUMS; nada foi alterado.", "لا يحتوي هذا الإصدار على ملف SHA256SUMS؛ لم يتغير شيء."),
    ("O SHA256SUMS não lista {0}; nada foi alterado.", "لا يذكر SHA256SUMS الملف {0}؛ لم يتغير شيء."),
    ("Esta versão não tem um arquivo para o seu tipo de instalação ({0}).", "لا يحتوي هذا الإصدار على ملف لنوع التثبيت لديك ({0})."),
    ("Caminho do AppImage inválido.", "مسار AppImage غير صالح."),
    ("Caminho do aplicativo inválido.", "مسار التطبيق غير صالح."),
    ("O endereço do arquivo não pertence às versões oficiais do whatRust.", "عنوان الملف ليس من إصدارات whatRust الرسمية."),
    ("Não foi possível criar uma pasta temporária: {0}", "تعذّر إنشاء مجلد مؤقت: {0}"),
    ("{0} está danificado (a soma de verificação não confere); nada foi alterado.", "{0} تالف (المجموع الاختباري غير مطابق)؛ لم يتغير شيء."),
    ("Não foi possível substituir {0}: {1}", "تعذّر استبدال {0}: {1}"),
    ("Não foi possível instalar a nova versão: {0}{1}", "تعذّر تثبيت الإصدار الجديد: {0}{1}"),
    ("Não foi possível descompactar a atualização.", "تعذّر فك ضغط التحديث."),
    ("A atualização não contém um aplicativo.", "لا يحتوي التحديث على تطبيق."),
    ("A atualização não contém um aplicativo válido.", "لا يحتوي التحديث على تطبيق صالح."),
    ("A instalação foi cancelada.", "أُلغي التثبيت."),
    ("O dpkg não conseguiu instalar o pacote ({0}).", "تعذّر على dpkg تثبيت الحزمة ({0})."),
    ("O Flatpak não conseguiu instalar a atualização ({0}). O pacote verificado está em {1}; instale com: flatpak install {2} --reinstall {1}", "تعذّر على Flatpak تثبيت التحديث ({0}). الحزمة الموثّقة في {1}؛ ثبّتها بالأمر: flatpak install {2} --reinstall {1}"),
    ("O pkexec não foi encontrado. O pacote verificado está em {0}; instale com: sudo dpkg -i {0}", "لم يُعثر على pkexec. الحزمة الموثّقة في {0}؛ ثبّتها بالأمر: sudo dpkg -i {0}"),
    ("Não foi possível iniciar o instalador: {0}", "تعذّر تشغيل المثبّت: {0}"),
    ("whatRust {0} está disponível", "whatRust {0} متاح"),
    ("Abra Configurações → Atualizações para ver as novidades e instalar.", "افتح الإعدادات ← التحديثات لمعرفة الجديد وتثبيته."),
    ("whatRust {0} foi instalado", "تم تثبيت whatRust {0}"),
    ("Reinicie o whatRust para usar a nova versão (Configurações → Atualizações).", "أعد تشغيل whatRust لاستخدام الإصدار الجديد (الإعدادات ← التحديثات)."),
    ("whatRust {0} está pronto para instalar", "whatRust {0} جاهز للتثبيت"),
    ("Abra Configurações → Atualizações e clique em Reiniciar e instalar.", "افتح الإعدادات ← التحديثات وانقر «إعادة التشغيل والتثبيت»."),
    ("Não há atualização instalada para reiniciar.", "لا يوجد تحديث مثبّت لإعادة التشغيل إليه."),
    ("Não foi possível reiniciar o whatRust. Abra-o manualmente.", "تعذّرت إعادة تشغيل whatRust. يرجى فتحه بنفسك."),
    ("Atualizar para {0}", "التحديث إلى {0}"),
    ("whatRust — Configurações", "whatRust — الإعدادات"),
    ("whatRust — Conta destacada", "whatRust — حساب منفصل"),
    ("Abrir", "فتح"),
];

/// Indonesian text for each Portuguese source string. A key missing here falls back to English.
static ID_TABLE: &[(&str, &str)] = &[
    ("A pasta não existe.", "Folder tidak ada."),
    ("Não é possível gravar nessa pasta.", "Folder itu tidak dapat ditulisi."),
    ("Todos os arquivos", "Semua berkas"),
    ("Salvar arquivo", "Simpan berkas"),
    ("Pasta de downloads", "Folder unduhan"),
    ("Som do aviso", "Suara pemberitahuan"),
    ("Áudio", "Audio"),
    ("Esse arquivo de som não pode ser usado.", "File suara itu tidak dapat digunakan."),
    ("Salvar backup do whatRust", "Simpan cadangan whatRust"),
    ("Restaurar backup do whatRust", "Pulihkan cadangan whatRust"),
    ("Este arquivo não é um backup do whatRust.", "Berkas ini bukan cadangan whatRust."),
    ("Este backup foi criado por uma versão mais nova do whatRust. Atualize o aplicativo e tente novamente.", "Cadangan ini dibuat oleh versi whatRust yang lebih baru. Perbarui aplikasi lalu coba lagi."),
    ("O backup foi criado por uma versão anterior do whatRust; configurações ausentes receberam os padrões atuais.", "Cadangan ini dibuat oleh versi whatRust yang lebih lama; pengaturan yang tidak ada diisi dengan nilai bawaan saat ini."),
    ("Opções exclusivas do macOS foram ignoradas neste sistema.", "Opsi khusus macOS diabaikan di sistem ini."),
    ("O modo somente barra de menus exige macOS 14 ou superior e foi desativado.", "Mode hanya bilah menu memerlukan macOS 14 atau lebih baru dan telah dinonaktifkan."),
    ("O modo de janela única exige macOS 14 ou superior e foi desativado.", "Mode satu jendela memerlukan macOS 14 atau lebih baru dan telah dinonaktifkan."),
    ("O proxy exige macOS 14 (Sonoma) ou superior e foi desativado no backup restaurado.", "Proxy memerlukan macOS 14 (Sonoma) atau lebih baru dan telah dinonaktifkan di cadangan yang dipulihkan."),
    ("Contas novas foram ignoradas: várias contas exigem macOS 14 ou superior.", "Akun baru dilewati: beberapa akun memerlukan macOS 14 atau lebih baru."),
    ("Ícone do aplicativo", "Ikon aplikasi"),
    ("A imagem tem mais de 5 MB.", "Gambar lebih besar dari 5 MB."),
    ("O arquivo não é uma imagem PNG.", "Berkas bukan gambar PNG."),
    ("A imagem precisa ser quadrada.", "Gambar harus persegi."),
    ("A imagem é grande demais (máximo {0} px).", "Gambar terlalu besar (maksimal {0} px)."),
    ("A imagem é pequena demais (mínimo {0} px).", "Gambar terlalu kecil (minimal {0} px)."),
    ("Não foi possível ler a imagem PNG.", "Gambar PNG tidak dapat dibaca."),
    ("Não é possível remover a última conta.", "Akun terakhir tidak dapat dihapus."),
    ("Conta não encontrada: {0}", "Akun tidak ditemukan: {0}"),
    ("Conta não encontrada", "Akun tidak ditemukan"),
    ("A ordem deve conter todas as contas uma única vez", "Urutan harus memuat setiap akun tepat satu kali"),
    ("Conta não está aberta", "Akun tidak terbuka"),
    ("{0}; e não foi possível restaurar a conta: {1}", "{0}; dan akun tidak dapat dipulihkan: {1}"),
    ("As senhas não coincidem.", "Kata sandi tidak cocok."),
    ("A senha deve ter pelo menos {0} caracteres.", "Kata sandi minimal {0} karakter."),
    ("O bloqueio já está ativado.", "Kunci sudah aktif."),
    ("O bloqueio não está ativado.", "Kunci tidak aktif."),
    ("A senha atual está incorreta.", "Kata sandi saat ini salah."),
    ("Defina uma senha de bloqueio primeiro.", "Setel kata sandi kunci terlebih dahulu."),
    ("A autenticação biométrica não está disponível neste dispositivo.", "Autentikasi biometrik tidak tersedia di perangkat ini."),
    ("Ativar desbloqueio por biometria no whatRust", "Aktifkan buka kunci biometrik di whatRust"),
    ("Desbloquear o whatRust", "Buka kunci whatRust"),
    ("Não foi possível confirmar a biometria.", "Biometrik tidak dapat dikonfirmasi."),
    ("O desbloqueio por biometria não está ativado.", "Buka kunci biometrik tidak aktif."),
    ("O tempo para confirmar a biometria terminou.", "Waktu untuk mengonfirmasi biometrik habis."),
    ("A redefinição precisa ser confirmada.", "Penyetelan ulang harus dikonfirmasi."),
    ("Endereço do proxy inválido. Use um nome de host ou um endereço IP, sem http://, usuário ou senha.", "Alamat proxy tidak valid. Gunakan nama host atau alamat IP, tanpa http://, nama pengguna, atau kata sandi."),
    ("Tipo de proxy inválido.", "Jenis proxy tidak valid."),
    ("A porta do proxy deve estar entre 1 e 65535.", "Port proxy harus antara 1 dan 65535."),
    ("Endereço do proxy inválido.", "Alamat proxy tidak valid."),
    ("O proxy exige macOS 14 (Sonoma) ou superior. Desative o proxy nas configurações.", "Proxy memerlukan macOS 14 (Sonoma) atau lebih baru. Matikan proxy di pengaturan."),
    ("O proxy exige macOS 14 (Sonoma) ou superior.", "Proxy memerlukan macOS 14 (Sonoma) atau lebih baru."),
    ("Não foi possível concluir a redefinição. Feche outras instâncias do whatRust e tente novamente.", "Penyetelan ulang tidak dapat diselesaikan. Tutup instance whatRust lainnya dan coba lagi."),
    ("whatRust — Bloqueado", "whatRust — Terkunci"),
    ("Download não encontrado", "Unduhan tidak ditemukan"),
    ("Download concluído", "Unduhan selesai"),
    ("Falha no download", "Unduhan gagal"),
    ("{0} — salvo no local escolhido.", "{0} — disimpan di lokasi yang dipilih."),
    ("Arquivo salvo no local escolhido.", "Berkas disimpan di lokasi yang dipilih."),
    ("Não foi possível baixar o arquivo. Tente novamente.", "Berkas tidak dapat diunduh. Coba lagi."),
    ("Não foi possível abrir o link", "Tidak dapat membuka tautan"),
    ("Não foi possível iniciar o navegador. Copie o link e abra-o no navegador.", "Tidak dapat memulai browser. Salin tautan dan buka di browser Anda."),
    ("Não foi possível abrir o arquivo", "Tidak dapat membuka berkas"),
    ("Abra o arquivo pela pasta em que ele foi salvo.", "Buka berkas dari folder tempat berkas disimpan."),
    ("Nenhum arquivo foi anexado", "Tidak ada berkas yang dilampirkan"),
    ("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).", "Item ini tidak dapat diseret langsung. Seret berkas dari File Explorer atau gunakan tombol lampir (+)."),
    ("Arquivos não anexados", "Berkas tidak dilampirkan"),
    ("Não foi possível processar os arquivos. Tente novamente.", "Berkas tidak dapat diproses. Coba lagi."),
    ("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.", "Berkas tidak dapat dikirim ke WhatsApp. Coba lagi."),
    ("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.", "WhatsApp belum siap menerima berkas. Coba lagi."),
    ("Imagem não colada", "Gambar tidak ditempel"),
    ("A imagem da área de transferência é grande demais. Salve-a e anexe o arquivo.", "Gambar di clipboard terlalu besar. Simpan dan lampirkan berkasnya."),
    ("Alguns arquivos não foram anexados", "Sebagian berkas tidak dilampirkan"),
    ("arquivo", "berkas"),
    ("arquivos", "berkas"),
    ("{0} {1} acima do limite de 500 MB", "{0} {1} melebihi batas 500 MB"),
    ("{0} {1} acima do total de 500 MB por envio", "{0} {1} melebihi total 500 MB per unggahan"),
    ("{0} {1} acima do limite de 200 arquivos", "{0} {1} melebihi batas 200 berkas"),
    ("pastas ou arquivos especiais: {0}", "folder atau berkas khusus: {0}"),
    ("{0} {1} sem permissão de leitura", "{0} {1} tanpa izin baca"),
    ("{0} {1} alterados durante a leitura", "{0} {1} berubah saat dibaca"),
    ("Não anexados: {0}.", "Tidak dilampirkan: {0}."),
    ("Nova mensagem", "Pesan baru"),
    ("Você tem uma nova mensagem.", "Anda punya pesan baru."),
    ("Você tem novas mensagens em {0} conversas.", "Anda punya pesan baru di {0} obrolan."),
    ("Você recebeu uma mensagem no WhatsApp.", "Anda menerima pesan di WhatsApp."),
    ("Teste do whatRust", "Tes whatRust"),
    ("Se você está vendo este aviso, o Windows exibiu o teste.", "Jika Anda melihat pemberitahuan ini, Windows menampilkan tes tersebut."),
    ("Ative as notificações antes do teste.", "Aktifkan notifikasi sebelum tes."),
    ("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.", "Tes diminta. Periksa banner dan pusat notifikasi Windows; diterimanya permintaan tidak memastikan notifikasi ditampilkan."),
    ("Não foi possível abrir as configurações do Windows", "Tidak dapat membuka pengaturan Windows"),
    ("Disponível no Windows", "Tersedia di Windows"),
    ("Não foi possível atualizar a inicialização automática: {0}", "Tidak dapat memperbarui mulai otomatis: {0}"),
    ("Não foi possível registrar o atalho (ele pode estar em uso): {0}", "Tidak dapat mendaftarkan pintasan (mungkin sedang dipakai): {0}"),
    ("O atalho para desfocar não pode ser igual ao atalho de mostrar/ocultar: {0}", "Pintasan buram tidak boleh sama dengan pintasan tampil/sembunyi: {0}"),
    ("Contas…", "Akun…"),
    ("Contas", "Akun"),
    ("Configurações", "Pengaturan"),
    ("Recarregar", "Muat ulang"),
    ("Sair", "Keluar"),
    ("Bloquear agora", "Kunci sekarang"),
    ("Bloquear", "Kunci"),
    ("{0} conversas não lidas — WhatsApp", "{0} obrolan belum dibaca — WhatsApp"),
    ("Configurações do whatRust", "Pengaturan whatRust"),
    ("Voltar ao WhatsApp", "Kembali ke WhatsApp"),
    ("Desfoque de privacidade…", "Buram privasi…"),
    ("Recarregar conta", "Muat ulang akun"),
    ("Sair do whatRust", "Keluar dari whatRust"),
    ("Instalador do Windows (NSIS)", "Installer Windows (NSIS)"),
    ("Instalador do Windows (MSI)", "Installer Windows (MSI)"),
    ("Aplicativo do macOS", "Aplikasi macOS"),
    ("Compilado do código-fonte", "Dibangun dari sumber"),
    ("Outro tipo de instalação", "Jenis instalasi lain"),
    ("Compilado do código-fonte: atualize o código e compile de novo, ou instale uma versão publicada.", "Dibangun dari sumber: tarik kode terbaru dan bangun ulang, atau pasang rilis yang dipublikasikan."),
    ("Esta instalação não pode ser atualizada pelo whatRust. Baixe a nova versão na página de lançamentos ou use o gerenciador de pacotes.", "whatRust tidak dapat memperbarui instalasi ini. Unduh versi baru dari halaman rilis atau gunakan pengelola paket Anda."),
    ("Proxy inválido: {0}", "Proxy tidak valid: {0}"),
    ("Falha de rede: {0}", "Kesalahan jaringan: {0}"),
    ("Resposta inesperada do GitHub: {0}", "Jawaban tak terduga dari GitHub: {0}"),
    ("Não foi possível carregar as issues.", "Tidak dapat memuat issue."),
    ("Nenhuma versão publicada encontrada.", "Tidak ada rilis yang dipublikasikan."),
    ("Download interrompido: {0}", "Unduhan terputus: {0}"),
    ("Download incompleto ({0} de {1} bytes).", "Unduhan tidak lengkap ({0} dari {1} byte)."),
    ("Esta versão não tem o arquivo SHA256SUMS; nada foi alterado.", "Rilis ini tidak memiliki berkas SHA256SUMS; tidak ada yang diubah."),
    ("O SHA256SUMS não lista {0}; nada foi alterado.", "SHA256SUMS tidak mencantumkan {0}; tidak ada yang diubah."),
    ("Esta versão não tem um arquivo para o seu tipo de instalação ({0}).", "Rilis ini tidak memiliki berkas untuk jenis instalasi Anda ({0})."),
    ("Caminho do AppImage inválido.", "Jalur AppImage tidak valid."),
    ("Caminho do aplicativo inválido.", "Jalur aplikasi tidak valid."),
    ("O endereço do arquivo não pertence às versões oficiais do whatRust.", "Alamat berkas bukan salah satu rilis resmi whatRust."),
    ("Não foi possível criar uma pasta temporária: {0}", "Tidak dapat membuat folder sementara: {0}"),
    ("{0} está danificado (a soma de verificação não confere); nada foi alterado.", "{0} rusak (checksum tidak cocok); tidak ada yang diubah."),
    ("Não foi possível substituir {0}: {1}", "Tidak dapat mengganti {0}: {1}"),
    ("Não foi possível instalar a nova versão: {0}{1}", "Tidak dapat memasang versi baru: {0}{1}"),
    ("Não foi possível descompactar a atualização.", "Pembaruan tidak dapat diekstrak."),
    ("A atualização não contém um aplicativo.", "Pembaruan tidak berisi aplikasi."),
    ("A atualização não contém um aplicativo válido.", "Pembaruan tidak berisi aplikasi yang valid."),
    ("A instalação foi cancelada.", "Pemasangan dibatalkan."),
    ("O dpkg não conseguiu instalar o pacote ({0}).", "dpkg tidak dapat memasang paket ({0})."),
    ("O Flatpak não conseguiu instalar a atualização ({0}). O pacote verificado está em {1}; instale com: flatpak install {2} --reinstall {1}", "Flatpak tidak dapat memasang pembaruan ({0}). Bundel terverifikasi ada di {1}; pasang dengan: flatpak install {2} --reinstall {1}"),
    ("O pkexec não foi encontrado. O pacote verificado está em {0}; instale com: sudo dpkg -i {0}", "pkexec tidak ditemukan. Paket terverifikasi ada di {0}; pasang dengan: sudo dpkg -i {0}"),
    ("Não foi possível iniciar o instalador: {0}", "Tidak dapat memulai installer: {0}"),
    ("whatRust {0} está disponível", "whatRust {0} tersedia"),
    ("Abra Configurações → Atualizações para ver as novidades e instalar.", "Buka Pengaturan → Pembaruan untuk melihat yang baru dan memasangnya."),
    ("whatRust {0} foi instalado", "whatRust {0} telah dipasang"),
    ("Reinicie o whatRust para usar a nova versão (Configurações → Atualizações).", "Mulai ulang whatRust untuk memakai versi baru (Pengaturan → Pembaruan)."),
    ("whatRust {0} está pronto para instalar", "whatRust {0} siap dipasang"),
    ("Abra Configurações → Atualizações e clique em Reiniciar e instalar.", "Buka Pengaturan → Pembaruan dan klik Mulai ulang dan pasang."),
    ("Não há atualização instalada para reiniciar.", "Tidak ada pembaruan terpasang untuk dimulai ulang."),
    ("Não foi possível reiniciar o whatRust. Abra-o manualmente.", "Tidak dapat memulai ulang whatRust. Silakan buka sendiri."),
    ("Atualizar para {0}", "Perbarui ke {0}"),
    ("whatRust — Configurações", "whatRust — Pengaturan"),
    ("whatRust — Conta destacada", "whatRust — Akun terpisah"),
    ("Abrir", "Buka"),
];

/// Turkish text for each Portuguese source string. A key missing here falls back to English.
static TR_TABLE: &[(&str, &str)] = &[
    // download folder and app icon
    ("A pasta não existe.", "Klasör mevcut değil."),
    ("Não é possível gravar nessa pasta.", "Bu klasöre yazılamıyor."),
    ("Todos os arquivos", "Tüm dosyalar"),
    ("Salvar arquivo", "Dosyayı kaydet"),
    ("Pasta de downloads", "İndirilenler klasörü"),
    ("Som do aviso", "Bildirim sesi"),
    ("Áudio", "Ses"),
    ("Esse arquivo de som não pode ser usado.", "Bu ses dosyası kullanılamaz."),
    ("Salvar backup do whatRust", "whatRust yedeğini kaydet"),
    ("Restaurar backup do whatRust", "whatRust yedeğini geri yükle"),
    ("Este arquivo não é um backup do whatRust.", "Bu dosya bir whatRust yedeği değil."),
    ("Ícone do aplicativo", "Uygulama simgesi"),
    ("A imagem tem mais de 5 MB.", "Görsel 5 MB boyutundan büyük."),
    ("O arquivo não é uma imagem PNG.", "Dosya bir PNG görseli değil."),
    ("A imagem precisa ser quadrada.", "Görsel kare olmalıdır."),
    ("A imagem é grande demais (máximo {0} px).", "Görsel çok büyük (en fazla {0} px)."),
    ("A imagem é pequena demais (mínimo {0} px).", "Görsel çok küçük (en az {0} px)."),
    ("Não foi possível ler a imagem PNG.", "PNG görseli okunamadı."),
    // accounts
    ("Não é possível remover a última conta.", "Son hesap kaldırılamaz."),
    ("Conta não encontrada: {0}", "Hesap bulunamadı: {0}"),
    ("Conta não encontrada", "Hesap bulunamadı"),
    ("A ordem deve conter todas as contas uma única vez", "Sıralama her hesabı tam olarak bir kez içermelidir"),
    ("Conta não está aberta", "Hesap açık değil"),
    ("{0}; e não foi possível restaurar a conta: {1}", "{0}; ve hesap geri yüklenemedi: {1}"),
    // lock / password
    ("As senhas não coincidem.", "Parolalar eşleşmiyor."),
    ("A senha deve ter pelo menos {0} caracteres.", "Parola en az {0} karakter olmalıdır."),
    ("O bloqueio já está ativado.", "Kilit zaten açık."),
    ("O bloqueio não está ativado.", "Kilit açık değil."),
    ("A senha atual está incorreta.", "Mevcut parola yanlış."),
    ("Defina uma senha de bloqueio primeiro.", "Önce bir kilit parolası belirleyin."),
    ("A autenticação biométrica não está disponível neste dispositivo.", "Bu cihazda biyometrik kimlik doğrulama kullanılamıyor."),
    ("Ativar desbloqueio por biometria no whatRust", "whatRust'ta biyometrik kilit açmayı etkinleştir"),
    ("Desbloquear o whatRust", "whatRust kilidini aç"),
    ("Não foi possível confirmar a biometria.", "Biyometrik doğrulama yapılamadı."),
    ("O desbloqueio por biometria não está ativado.", "Biyometrik kilit açma etkin değil."),
    ("O tempo para confirmar a biometria terminou.", "Biyometrik doğrulama süresi doldu."),
    ("A redefinição precisa ser confirmada.", "Sıfırlama işlemi onaylanmalıdır."),
    ("Endereço do proxy inválido. Use um nome de host ou um endereço IP, sem http://, usuário ou senha.", "Geçersiz proxy adresi. http://, kullanıcı adı veya parola olmadan bir sunucu adı ya da IP adresi kullanın."),
    ("Tipo de proxy inválido.", "Geçersiz proxy türü."),
    ("A porta do proxy deve estar entre 1 e 65535.", "Proxy bağlantı noktası 1 ile 65535 arasında olmalıdır."),
    ("Endereço do proxy inválido.", "Geçersiz proxy adresi."),
    ("O proxy exige macOS 14 (Sonoma) ou superior. Desative o proxy nas configurações.", "Proxy için macOS 14 (Sonoma) veya üzeri gerekir. Ayarlardan proxy'yi kapatın."),
    ("O proxy exige macOS 14 (Sonoma) ou superior.", "Proxy için macOS 14 (Sonoma) veya üzeri gerekir."),
    ("Não foi possível concluir a redefinição. Feche outras instâncias do whatRust e tente novamente.", "Sıfırlama tamamlanamadı. Diğer whatRust pencerelerini kapatıp tekrar deneyin."),
    ("whatRust — Bloqueado", "whatRust — Kilitli"),
    // downloads / files
    ("Download não encontrado", "İndirme bulunamadı"),
    ("Download concluído", "İndirme tamamlandı"),
    ("Falha no download", "İndirme başarısız"),
    ("{0} — salvo no local escolhido.", "{0} — seçilen konuma kaydedildi."),
    ("Arquivo salvo no local escolhido.", "Dosya seçilen konuma kaydedildi."),
    ("Não foi possível baixar o arquivo. Tente novamente.", "Dosya indirilemedi. Tekrar deneyin."),
    ("Não foi possível abrir o link", "Bağlantı açılamadı"),
    ("Não foi possível iniciar o navegador. Copie o link e abra-o no navegador.", "Tarayıcı başlatılamadı. Bağlantıyı kopyalayıp tarayıcınızda açın."),
    ("Não foi possível abrir o arquivo", "Dosya açılamadı"),
    ("Abra o arquivo pela pasta em que ele foi salvo.", "Dosyayı kaydedildiği klasörden açın."),
    // drag and drop
    ("Nenhum arquivo foi anexado", "Hiçbir dosya eklenmedi"),
    ("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).", "Bu öğe doğrudan sürüklenemiyor. Dosyayı Dosya Gezgini'nden sürükleyin veya ekle (+) düğmesini kullanın."),
    ("Arquivos não anexados", "Dosyalar eklenmedi"),
    ("Não foi possível processar os arquivos. Tente novamente.", "Dosyalar işlenemedi. Tekrar deneyin."),
    ("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.", "Dosyalar WhatsApp'a gönderilemedi. Tekrar deneyin."),
    ("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.", "WhatsApp dosyaları almaya henüz hazır değildi. Tekrar deneyin."),
    ("Imagem não colada", "Görsel yapıştırılamadı"),
    ("A imagem da área de transferência é grande demais. Salve-a e anexe o arquivo.", "Panodaki görsel çok büyük. Görseli kaydedip dosya olarak ekleyin."),
    ("Alguns arquivos não foram anexados", "Bazı dosyalar eklenmedi"),
    ("arquivo", "dosya"),
    ("arquivos", "dosya"),
    ("{0} {1} acima do limite de 500 MB", "{0} {1} 500 MB sınırını aşıyor"),
    ("{0} {1} acima do total de 500 MB por envio", "{0} {1} gönderim başına 500 MB toplam sınırını aşıyor"),
    ("{0} {1} acima do limite de 200 arquivos", "{0} {1} 200 dosya sınırını aşıyor"),
    ("pastas ou arquivos especiais: {0}", "klasörler veya özel dosyalar: {0}"),
    ("{0} {1} sem permissão de leitura", "{0} {1} okuma iznine sahip değil"),
    ("{0} {1} alterados durante a leitura", "{0} {1} okuma sırasında değişti"),
    ("Não anexados: {0}.", "Eklenmeyenler: {0}."),
    // notifications
    ("Nova mensagem", "Yeni mesaj"),
    ("Você tem uma nova mensagem.", "Yeni bir mesajınız var."),
    ("Você tem novas mensagens em {0} conversas.", "{0} sohbette yeni mesajlarınız var."),
    ("Você recebeu uma mensagem no WhatsApp.", "WhatsApp'ta bir mesaj aldınız."),
    ("Teste do whatRust", "whatRust testi"),
    ("Se você está vendo este aviso, o Windows exibiu o teste.", "Bu bildirimi görüyorsanız Windows testi görüntülemiştir."),
    ("Ative as notificações antes do teste.", "Testten önce bildirimleri açın."),
    ("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.", "Test istendi. Bildirim başlığını ve Windows bildirim merkezini kontrol edin; kabul edilmesi görüntülendiğini doğrulamaz."),
    ("Não foi possível abrir as configurações do Windows", "Windows ayarları açılamadı"),
    ("Disponível no Windows", "Windows'ta kullanılabilir"),
    // settings side effects
    ("Não foi possível atualizar a inicialização automática: {0}", "Otomatik başlatma güncellenemedi: {0}"),
    ("Não foi possível registrar o atalho (ele pode estar em uso): {0}", "Kısayol kaydedilemedi (kullanımda olabilir): {0}"),
    ("O atalho para desfocar não pode ser igual ao atalho de mostrar/ocultar: {0}", "Bulanıklaştırma kısayolu, göster/gizle kısayoluyla aynı olamaz: {0}"),
    // tray and menus
    ("Contas…", "Hesaplar…"),
    ("Contas", "Hesaplar"),
    ("Configurações", "Ayarlar"),
    ("Recarregar", "Yenile"),
    ("Sair", "Çıkış"),
    ("Bloquear agora", "Şimdi kilitle"),
    ("Bloquear", "Kilitle"),
    ("{0} conversas não lidas — WhatsApp", "{0} okunmamış sohbet — WhatsApp"),
    ("Configurações do whatRust", "whatRust ayarları"),
    ("Voltar ao WhatsApp", "WhatsApp'a dön"),
    ("Desfoque de privacidade…", "Gizlilik bulanıklığı…"),
    ("Recarregar conta", "Hesabı yenile"),
    ("Sair do whatRust", "whatRust'tan çık"),
    // updates
    ("Instalador do Windows (NSIS)", "Windows yükleyicisi (NSIS)"),
    ("Instalador do Windows (MSI)", "Windows yükleyicisi (MSI)"),
    ("Aplicativo do macOS", "macOS uygulaması"),
    ("Compilado do código-fonte", "Kaynak koddan derlendi"),
    ("Outro tipo de instalação", "Diğer kurulum türü"),
    ("Compilado do código-fonte: atualize o código e compile de novo, ou instale uma versão publicada.", "Kaynak koddan derlendi: en güncel kodu çekip yeniden derleyin veya yayınlanmış bir sürüm kurun."),
    ("Esta instalação não pode ser atualizada pelo whatRust. Baixe a nova versão na página de lançamentos ou use o gerenciador de pacotes.", "whatRust bu kurulumu güncelleyemiyor. Yeni sürümü sürümler sayfasından indirin veya paket yöneticinizi kullanın."),
    ("Proxy inválido: {0}", "Geçersiz proxy: {0}"),
    ("Falha de rede: {0}", "Ağ hatası: {0}"),
    ("Resposta inesperada do GitHub: {0}", "GitHub'dan beklenmeyen yanıt: {0}"),
    ("Nenhuma versão publicada encontrada.", "Yayınlanmış sürüm bulunamadı."),
    ("Download interrompido: {0}", "İndirme kesildi: {0}"),
    ("Download incompleto ({0} de {1} bytes).", "İndirme tamamlanamadı ({0} / {1} bayt)."),
    ("Esta versão não tem o arquivo SHA256SUMS; nada foi alterado.", "Bu sürümde SHA256SUMS dosyası yok; hiçbir şey değiştirilmedi."),
    ("O SHA256SUMS não lista {0}; nada foi alterado.", "SHA256SUMS {0} dosyasını listelemiyor; hiçbir şey değiştirilmedi."),
    ("Esta versão não tem um arquivo para o seu tipo de instalação ({0}).", "Bu sürümde kurulum türünüz ({0}) için bir dosya yok."),
    ("Caminho do AppImage inválido.", "Geçersiz AppImage yolu."),
    ("Caminho do aplicativo inválido.", "Geçersiz uygulama yolu."),
    ("O endereço do arquivo não pertence às versões oficiais do whatRust.", "Dosya adresi resmi whatRust sürümlerine ait değil."),
    ("Não foi possível criar uma pasta temporária: {0}", "Geçici klasör oluşturulamadı: {0}"),
    ("{0} está danificado (a soma de verificação não confere); nada foi alterado.", "{0} bozuk (sağlama toplamı eşleşmiyor); hiçbir şey değiştirilmedi."),
    ("Não foi possível substituir {0}: {1}", "{0} değiştirilemedi: {1}"),
    ("Não foi possível instalar a nova versão: {0}{1}", "Yeni sürüm kurulamadı: {0}{1}"),
    ("Não foi possível descompactar a atualização.", "Güncelleme açılamadı."),
    ("A atualização não contém um aplicativo.", "Güncelleme bir uygulama içermiyor."),
    ("A atualização não contém um aplicativo válido.", "Güncelleme geçerli bir uygulama içermiyor."),
    ("A instalação foi cancelada.", "Kurulum iptal edildi."),
    ("O dpkg não conseguiu instalar o pacote ({0}).", "dpkg paketi kuramadı ({0})."),
    ("O Flatpak não conseguiu instalar a atualização ({0}). O pacote verificado está em {1}; instale com: flatpak install {2} --reinstall {1}", "Flatpak güncellemeyi kuramadı ({0}). Doğrulanmış paket {1} konumunda; şu komutla kurun: flatpak install {2} --reinstall {1}"),
    ("O pkexec não foi encontrado. O pacote verificado está em {0}; instale com: sudo dpkg -i {0}", "pkexec bulunamadı. Doğrulanmış paket {0} konumunda; şu komutla kurun: sudo dpkg -i {0}"),
    ("Não foi possível iniciar o instalador: {0}", "Yükleyici başlatılamadı: {0}"),
    ("whatRust {0} está disponível", "whatRust {0} kullanılabilir"),
    ("Abra Configurações → Atualizações para ver as novidades e instalar.", "Yenilikleri görmek ve kurmak için Ayarlar → Güncellemeler bölümünü açın."),
    ("whatRust {0} foi instalado", "whatRust {0} kuruldu"),
    ("Reinicie o whatRust para usar a nova versão (Configurações → Atualizações).", "Yeni sürümü kullanmak için whatRust'ı yeniden başlatın (Ayarlar → Güncellemeler)."),
    ("whatRust {0} está pronto para instalar", "whatRust {0} kuruluma hazır"),
    ("Abra Configurações → Atualizações e clique em Reiniciar e instalar.", "Ayarlar → Güncellemeler bölümünü açın ve Yeniden başlat ve kur düğmesine tıklayın."),
    ("Não há atualização instalada para reiniciar.", "Yeniden başlatılacak kurulu bir güncelleme yok."),
    ("Não foi possível reiniciar o whatRust. Abra-o manualmente.", "whatRust yeniden başlatılamadı. Lütfen elle açın."),
    ("Atualizar para {0}", "{0} sürümüne güncelle"),
    // window titles
    ("whatRust — Configurações", "whatRust — Ayarlar"),
    ("whatRust — Conta destacada", "whatRust — Ayrı hesap"),
    ("Este backup foi criado por uma versão mais nova do whatRust. Atualize o aplicativo e tente novamente.", "Bu yedek whatRust'ın daha yeni bir sürümüyle oluşturulmuş. Uygulamayı güncelleyip tekrar deneyin."),
    ("O backup foi criado por uma versão anterior do whatRust; configurações ausentes receberam os padrões atuais.", "Yedek whatRust'ın eski bir sürümüyle oluşturulmuş; eksik ayarlar şimdiki varsayılan değerleri aldı."),
    ("Opções exclusivas do macOS foram ignoradas neste sistema.", "macOS'a özgü seçenekler bu sistemde yok sayıldı."),
    ("O modo somente barra de menus exige macOS 14 ou superior e foi desativado.", "Yalnızca menü çubuğu modu macOS 14 veya üstünü gerektirir ve kapatıldı."),
    ("O modo de janela única exige macOS 14 ou superior e foi desativado.", "Tek pencere modu macOS 14 veya üstünü gerektirir ve kapatıldı."),
    ("O proxy exige macOS 14 (Sonoma) ou superior e foi desativado no backup restaurado.", "Proxy macOS 14 (Sonoma) veya üstünü gerektirir ve geri yüklenen yedekte kapatıldı."),
    ("Contas novas foram ignoradas: várias contas exigem macOS 14 ou superior.", "Yeni hesaplar atlandı: birden çok hesap macOS 14 veya üstünü gerektirir."),
    ("Não foi possível carregar as issues.", "Sorunlar yüklenemedi."),
    ("Abrir", "Aç"),
];

/// Polish text for each Portuguese source string. A key missing here falls back to English.
static PL_TABLE: &[(&str, &str)] = &[
    // download folder and app icon
    ("A pasta não existe.", "Folder nie istnieje."),
    ("Não é possível gravar nessa pasta.", "Nie można zapisywać w tym folderze."),
    ("Todos os arquivos", "Wszystkie pliki"),
    ("Salvar arquivo", "Zapisz plik"),
    ("Pasta de downloads", "Folder pobierania"),
    ("Som do aviso", "Dźwięk powiadomienia"),
    ("Áudio", "Dźwięk"),
    ("Esse arquivo de som não pode ser usado.", "Nie można użyć tego pliku dźwiękowego."),
    ("Salvar backup do whatRust", "Zapisz kopię zapasową whatRust"),
    ("Restaurar backup do whatRust", "Przywróć kopię zapasową whatRust"),
    ("Este arquivo não é um backup do whatRust.", "Ten plik nie jest kopią zapasową whatRust."),
    ("Este backup foi criado por uma versão mais nova do whatRust. Atualize o aplicativo e tente novamente.", "Ta kopia zapasowa pochodzi z nowszej wersji whatRust. Zaktualizuj aplikację i spróbuj ponownie."),
    ("O backup foi criado por uma versão anterior do whatRust; configurações ausentes receberam os padrões atuais.", "Ta kopia zapasowa pochodzi ze starszej wersji whatRust; brakujące ustawienia otrzymały obecne wartości domyślne."),
    ("Opções exclusivas do macOS foram ignoradas neste sistema.", "Opcje dostępne tylko w macOS zostały w tym systemie pominięte."),
    ("O modo somente barra de menus exige macOS 14 ou superior e foi desativado.", "Tryb samego paska menu wymaga systemu macOS 14 lub nowszego i został wyłączony."),
    ("O modo de janela única exige macOS 14 ou superior e foi desativado.", "Tryb jednego okna wymaga systemu macOS 14 lub nowszego i został wyłączony."),
    ("O proxy exige macOS 14 (Sonoma) ou superior e foi desativado no backup restaurado.", "Proxy wymaga systemu macOS 14 (Sonoma) lub nowszego i zostało wyłączone w przywróconej kopii."),
    ("Contas novas foram ignoradas: várias contas exigem macOS 14 ou superior.", "Nowe konta zostały pominięte: obsługa wielu kont wymaga systemu macOS 14 lub nowszego."),
    ("Ícone do aplicativo", "Ikona aplikacji"),
    ("A imagem tem mais de 5 MB.", "Obraz jest większy niż 5 MB."),
    ("O arquivo não é uma imagem PNG.", "Plik nie jest obrazem PNG."),
    ("A imagem precisa ser quadrada.", "Obraz musi być kwadratowy."),
    ("A imagem é grande demais (máximo {0} px).", "Obraz jest za duży (maksymalnie {0} px)."),
    ("A imagem é pequena demais (mínimo {0} px).", "Obraz jest za mały (minimalnie {0} px)."),
    ("Não foi possível ler a imagem PNG.", "Nie udało się odczytać obrazu PNG."),
    // accounts
    ("Não é possível remover a última conta.", "Nie można usunąć ostatniego konta."),
    ("Conta não encontrada: {0}", "Nie znaleziono konta: {0}"),
    ("Conta não encontrada", "Nie znaleziono konta"),
    ("A ordem deve conter todas as contas uma única vez", "Kolejność musi zawierać każde konto dokładnie raz"),
    ("Conta não está aberta", "Konto nie jest otwarte"),
    ("{0}; e não foi possível restaurar a conta: {1}", "{0}; nie udało się też przywrócić konta: {1}"),
    // lock / password
    ("As senhas não coincidem.", "Hasła nie są takie same."),
    ("A senha deve ter pelo menos {0} caracteres.", "Minimalna liczba znaków w haśle: {0}."),
    ("O bloqueio já está ativado.", "Blokada jest już włączona."),
    ("O bloqueio não está ativado.", "Blokada nie jest włączona."),
    ("A senha atual está incorreta.", "Obecne hasło jest nieprawidłowe."),
    ("Defina uma senha de bloqueio primeiro.", "Najpierw ustaw hasło blokady."),
    ("A autenticação biométrica não está disponível neste dispositivo.", "Uwierzytelnianie biometryczne nie jest dostępne na tym urządzeniu."),
    ("Ativar desbloqueio por biometria no whatRust", "Włącz odblokowywanie biometryczne w whatRust"),
    ("Desbloquear o whatRust", "Odblokuj whatRust"),
    ("Não foi possível confirmar a biometria.", "Nie udało się potwierdzić biometrii."),
    ("O desbloqueio por biometria não está ativado.", "Odblokowywanie biometryczne nie jest włączone."),
    ("O tempo para confirmar a biometria terminou.", "Upłynął czas na potwierdzenie biometrii."),
    ("A redefinição precisa ser confirmada.", "Reset wymaga potwierdzenia."),
    ("Endereço do proxy inválido. Use um nome de host ou um endereço IP, sem http://, usuário ou senha.", "Nieprawidłowy adres proxy. Użyj nazwy hosta lub adresu IP, bez http://, nazwy użytkownika i hasła."),
    ("Tipo de proxy inválido.", "Nieprawidłowy typ proxy."),
    ("A porta do proxy deve estar entre 1 e 65535.", "Port proxy musi mieścić się w zakresie od 1 do 65535."),
    ("Endereço do proxy inválido.", "Nieprawidłowy adres proxy."),
    ("O proxy exige macOS 14 (Sonoma) ou superior. Desative o proxy nas configurações.", "Proxy wymaga systemu macOS 14 (Sonoma) lub nowszego. Wyłącz proxy w ustawieniach."),
    ("O proxy exige macOS 14 (Sonoma) ou superior.", "Proxy wymaga systemu macOS 14 (Sonoma) lub nowszego."),
    ("Não foi possível concluir a redefinição. Feche outras instâncias do whatRust e tente novamente.", "Nie udało się dokończyć resetowania. Zamknij inne uruchomione kopie whatRust i spróbuj ponownie."),
    ("whatRust — Bloqueado", "whatRust — Zablokowano"),
    // downloads / files
    ("Download não encontrado", "Nie znaleziono pobranego pliku"),
    ("Download concluído", "Pobieranie ukończone"),
    ("Falha no download", "Błąd pobierania"),
    ("{0} — salvo no local escolhido.", "{0} — zapisano w wybranym miejscu."),
    ("Arquivo salvo no local escolhido.", "Plik zapisano w wybranym miejscu."),
    ("Não foi possível baixar o arquivo. Tente novamente.", "Nie udało się pobrać pliku. Spróbuj ponownie."),
    ("Não foi possível abrir o link", "Nie udało się otworzyć linku"),
    ("Não foi possível iniciar o navegador. Copie o link e abra-o no navegador.", "Nie udało się uruchomić przeglądarki. Skopiuj link i otwórz go w przeglądarce."),
    ("Não foi possível abrir o arquivo", "Nie udało się otworzyć pliku"),
    ("Abra o arquivo pela pasta em que ele foi salvo.", "Otwórz plik z folderu, w którym został zapisany."),
    // drag and drop
    ("Nenhum arquivo foi anexado", "Nie załączono żadnego pliku"),
    ("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).", "Tego elementu nie można przeciągnąć bezpośrednio. Przeciągnij plik z Eksploratora plików lub użyj przycisku załączania (+)."),
    ("Arquivos não anexados", "Nie załączono plików"),
    ("Não foi possível processar os arquivos. Tente novamente.", "Nie udało się przetworzyć plików. Spróbuj ponownie."),
    ("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.", "Nie udało się wysłać plików do WhatsApp. Spróbuj ponownie."),
    ("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.", "WhatsApp nie był jeszcze gotowy na przyjęcie plików. Spróbuj ponownie."),
    ("Imagem não colada", "Nie wklejono obrazu"),
    ("A imagem da área de transferência é grande demais. Salve-a e anexe o arquivo.", "Obraz w schowku jest za duży. Zapisz go i załącz jako plik."),
    ("Alguns arquivos não foram anexados", "Niektóre pliki nie zostały załączone"),
    ("arquivo", "plik"),
    ("arquivos", "pliki"),
    ("{0} {1} acima do limite de 500 MB", "{1} ponad limit 500 MB ({0})"),
    ("{0} {1} acima do total de 500 MB por envio", "{1} ponad łączny limit 500 MB na wysyłkę ({0})"),
    ("{0} {1} acima do limite de 200 arquivos", "{1} ponad limit 200 plików ({0})"),
    ("pastas ou arquivos especiais: {0}", "foldery lub pliki specjalne ({0})"),
    ("{0} {1} sem permissão de leitura", "{1} bez uprawnień do odczytu ({0})"),
    ("{0} {1} alterados durante a leitura", "{1} ze zmianami podczas odczytu ({0})"),
    ("Não anexados: {0}.", "Nie załączono: {0}."),
    // notifications
    ("Nova mensagem", "Nowa wiadomość"),
    ("Você tem uma nova mensagem.", "Masz nową wiadomość."),
    ("Você tem novas mensagens em {0} conversas.", "Czaty z nowymi wiadomościami: {0}."),
    ("Você recebeu uma mensagem no WhatsApp.", "Masz nową wiadomość na WhatsApp."),
    ("Teste do whatRust", "Test whatRust"),
    ("Se você está vendo este aviso, o Windows exibiu o teste.", "Jeśli widzisz to powiadomienie, Windows wyświetlił test."),
    ("Ative as notificações antes do teste.", "Przed testem włącz powiadomienia."),
    ("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.", "Wysłano prośbę o test. Sprawdź baner i centrum powiadomień Windows; przyjęcie prośby nie potwierdza wyświetlenia."),
    ("Não foi possível abrir as configurações do Windows", "Nie udało się otworzyć ustawień Windows"),
    ("Disponível no Windows", "Dostępne w systemie Windows"),
    // settings side effects
    ("Não foi possível atualizar a inicialização automática: {0}", "Nie udało się zaktualizować automatycznego uruchamiania: {0}"),
    ("Não foi possível registrar o atalho (ele pode estar em uso): {0}", "Nie udało się zarejestrować skrótu (może być już używany): {0}"),
    ("O atalho para desfocar não pode ser igual ao atalho de mostrar/ocultar: {0}", "Skrót rozmycia nie może być taki sam jak skrót pokazywania i ukrywania: {0}"),
    // tray and menus
    ("Contas…", "Konta…"),
    ("Contas", "Konta"),
    ("Configurações", "Ustawienia"),
    ("Recarregar", "Wczytaj ponownie"),
    ("Sair", "Zakończ"),
    ("Bloquear agora", "Zablokuj teraz"),
    ("Bloquear", "Zablokuj"),
    ("{0} conversas não lidas — WhatsApp", "Nieprzeczytane czaty: {0} — WhatsApp"),
    ("Configurações do whatRust", "Ustawienia whatRust"),
    ("Voltar ao WhatsApp", "Wróć do WhatsApp"),
    ("Desfoque de privacidade…", "Rozmycie prywatności…"),
    ("Recarregar conta", "Wczytaj konto ponownie"),
    ("Sair do whatRust", "Zakończ whatRust"),
    // updates
    ("Instalador do Windows (NSIS)", "Instalator Windows (NSIS)"),
    ("Instalador do Windows (MSI)", "Instalator Windows (MSI)"),
    ("Aplicativo do macOS", "Aplikacja macOS"),
    ("Compilado do código-fonte", "Skompilowano z kodu źródłowego"),
    ("Outro tipo de instalação", "Inny typ instalacji"),
    ("Compilado do código-fonte: atualize o código e compile de novo, ou instale uma versão publicada.", "Skompilowano z kodu źródłowego: pobierz najnowszy kod i skompiluj ponownie albo zainstaluj opublikowaną wersję."),
    ("Esta instalação não pode ser atualizada pelo whatRust. Baixe a nova versão na página de lançamentos ou use o gerenciador de pacotes.", "whatRust nie może zaktualizować tej instalacji. Pobierz nową wersję ze strony wydań lub użyj menedżera pakietów."),
    ("Proxy inválido: {0}", "Nieprawidłowe proxy: {0}"),
    ("Falha de rede: {0}", "Błąd sieci: {0}"),
    ("Resposta inesperada do GitHub: {0}", "Nieoczekiwana odpowiedź z GitHuba: {0}"),
    ("Não foi possível carregar as issues.", "Nie udało się wczytać zgłoszeń."),
    ("Nenhuma versão publicada encontrada.", "Nie znaleziono żadnej opublikowanej wersji."),
    ("Download interrompido: {0}", "Pobieranie przerwane: {0}"),
    ("Download incompleto ({0} de {1} bytes).", "Pobieranie niekompletne ({0} z {1} bajtów)."),
    ("Esta versão não tem o arquivo SHA256SUMS; nada foi alterado.", "Ta wersja nie zawiera pliku SHA256SUMS; nic nie zostało zmienione."),
    ("O SHA256SUMS não lista {0}; nada foi alterado.", "Plik SHA256SUMS nie zawiera pozycji {0}; nic nie zostało zmienione."),
    ("Esta versão não tem um arquivo para o seu tipo de instalação ({0}).", "Ta wersja nie zawiera pliku dla Twojego typu instalacji ({0})."),
    ("Caminho do AppImage inválido.", "Nieprawidłowa ścieżka AppImage."),
    ("Caminho do aplicativo inválido.", "Nieprawidłowa ścieżka aplikacji."),
    ("O endereço do arquivo não pertence às versões oficiais do whatRust.", "Adres pliku nie należy do oficjalnych wydań whatRust."),
    ("Não foi possível criar uma pasta temporária: {0}", "Nie udało się utworzyć folderu tymczasowego: {0}"),
    ("{0} está danificado (a soma de verificação não confere); nada foi alterado.", "Plik {0} jest uszkodzony (suma kontrolna się nie zgadza); nic nie zostało zmienione."),
    ("Não foi possível substituir {0}: {1}", "Nie udało się zastąpić {0}: {1}"),
    ("Não foi possível instalar a nova versão: {0}{1}", "Nie udało się zainstalować nowej wersji: {0}{1}"),
    ("Não foi possível descompactar a atualização.", "Nie udało się rozpakować aktualizacji."),
    ("A atualização não contém um aplicativo.", "Aktualizacja nie zawiera aplikacji."),
    ("A atualização não contém um aplicativo válido.", "Aktualizacja nie zawiera prawidłowej aplikacji."),
    ("A instalação foi cancelada.", "Instalacja została anulowana."),
    ("O dpkg não conseguiu instalar o pacote ({0}).", "Program dpkg nie mógł zainstalować pakietu ({0})."),
    ("O Flatpak não conseguiu instalar a atualização ({0}). O pacote verificado está em {1}; instale com: flatpak install {2} --reinstall {1}", "Flatpak nie mógł zainstalować aktualizacji ({0}). Sprawdzony pakiet znajduje się w {1}; zainstaluj go poleceniem: flatpak install {2} --reinstall {1}"),
    ("O pkexec não foi encontrado. O pacote verificado está em {0}; instale com: sudo dpkg -i {0}", "Nie znaleziono programu pkexec. Sprawdzony pakiet znajduje się w {0}; zainstaluj go poleceniem: sudo dpkg -i {0}"),
    ("Não foi possível iniciar o instalador: {0}", "Nie udało się uruchomić instalatora: {0}"),
    ("whatRust {0} está disponível", "Dostępny jest whatRust {0}"),
    ("Abra Configurações → Atualizações para ver as novidades e instalar.", "Otwórz Ustawienia → Aktualizacje, aby zobaczyć nowości i zainstalować."),
    ("whatRust {0} foi instalado", "Zainstalowano whatRust {0}"),
    ("Reinicie o whatRust para usar a nova versão (Configurações → Atualizações).", "Uruchom whatRust ponownie, aby korzystać z nowej wersji (Ustawienia → Aktualizacje)."),
    ("whatRust {0} está pronto para instalar", "whatRust {0} jest gotowy do instalacji"),
    ("Abra Configurações → Atualizações e clique em Reiniciar e instalar.", "Otwórz Ustawienia → Aktualizacje i kliknij „Uruchom ponownie i zainstaluj”."),
    ("Não há atualização instalada para reiniciar.", "Brak zainstalowanej aktualizacji, która wymaga ponownego uruchomienia."),
    ("Não foi possível reiniciar o whatRust. Abra-o manualmente.", "Nie udało się ponownie uruchomić whatRust. Otwórz aplikację ręcznie."),
    ("Atualizar para {0}", "Zaktualizuj do {0}"),
    // window titles
    ("whatRust — Configurações", "whatRust — Ustawienia"),
    ("whatRust — Conta destacada", "whatRust — Odłączone konto"),
    ("Abrir", "Otwórz"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portuguese_is_the_identity() {
        assert_eq!(tr_in(Lang::PtBr, "Sair"), "Sair");
    }

    #[test]
    fn english_translates_and_falls_back() {
        assert_eq!(tr_in(Lang::En, "Sair"), "Quit");
        assert_eq!(tr_in(Lang::En, "texto sem tradução"), "texto sem tradução");
    }

    #[test]
    fn spanish_translates_and_falls_back() {
        assert_eq!(tr_in(Lang::Es, "Sair"), "Salir");
        assert_eq!(tr_in(Lang::Es, "texto sem tradução"), "texto sem tradução");
        assert_eq!(
            trf_in(Lang::Es, "Conta não encontrada: {0}", &[&"acct-1"]),
            "Cuenta no encontrada: acct-1"
        );
    }

    /// English is mandatory; every other table may lag behind (a missing key
    /// falls back to English) but must not carry stale keys, duplicates or
    /// broken placeholders.
    #[test]
    fn translation_tables_are_consistent_with_english() {
        let tables: [(&str, &[(&str, &str)]); 5] = [
            ("Spanish", ES_TABLE),
            ("Arabic", AR_TABLE),
            ("Indonesian", ID_TABLE),
            ("Turkish", TR_TABLE),
            ("Polish", PL_TABLE),
        ];
        for (name, table) in tables {
            for (i, (pt, text)) in table.iter().enumerate() {
                assert!(
                    english(pt).is_some(),
                    "{name} entry with no English one: {pt}"
                );
                assert!(
                    table[i + 1..].iter().all(|(other, _)| other != pt),
                    "duplicate {name} key {pt}"
                );
                for n in 0..4 {
                    let ph = format!("{{{n}}}");
                    assert_eq!(
                        pt.contains(&ph),
                        text.contains(&ph),
                        "{name} placeholder {ph} in {pt}"
                    );
                }
            }
        }
    }

    #[test]
    fn arabic_and_indonesian_translate_and_fall_back() {
        assert_eq!(tr_in(Lang::Ar, "Sair"), "إنهاء");
        assert_eq!(tr_in(Lang::Id, "Sair"), "Keluar");
        assert_eq!(tr_in(Lang::Ar, "texto sem tradução"), "texto sem tradução");
        assert_eq!(
            trf_in(Lang::Id, "Conta não encontrada: {0}", &[&"acct-1"]),
            "Akun tidak ditemukan: acct-1"
        );
        assert_eq!(sanitize_code("ar"), AR);
        assert_eq!(sanitize_code("id-ID"), ID);
    }

    #[test]
    fn turkish_translates_and_falls_back() {
        assert_eq!(tr_in(Lang::Tr, "Sair"), "Çıkış");
        assert_eq!(tr_in(Lang::Tr, "Configurações"), "Ayarlar");
        assert_eq!(tr_in(Lang::Tr, "texto sem tradução"), "texto sem tradução");
        assert_eq!(
            trf_in(Lang::Tr, "Conta não encontrada: {0}", &[&"acct-1"]),
            "Hesap bulunamadı: acct-1"
        );
        assert_eq!(sanitize_code("tr"), TR);
        assert_eq!(sanitize_code("tr-TR"), TR);
        assert_eq!(Lang::from_code("tr_TR.UTF-8"), Lang::Tr);
        assert_eq!(Lang::from_code("tr"), Lang::Tr);
        assert_eq!(Lang::from_code("tru"), Lang::En);
    }

    #[test]
    fn polish_translates_and_falls_back() {
        assert_eq!(tr_in(Lang::Pl, "Sair"), "Zakończ");
        assert_eq!(tr_in(Lang::Pl, "Configurações"), "Ustawienia");
        assert_eq!(tr_in(Lang::Pl, "texto sem tradução"), "texto sem tradução");
        assert_eq!(
            trf_in(Lang::Pl, "Conta não encontrada: {0}", &[&"acct-1"]),
            "Nie znaleziono konta: acct-1"
        );
        // The count follows the noun, so it needs no Polish plural forms.
        assert_eq!(
            trf_in(
                Lang::Pl,
                "{0} {1} acima do limite de 500 MB",
                &[&5, &tr_in(Lang::Pl, "arquivos")]
            ),
            "pliki ponad limit 500 MB (5)"
        );
        assert_eq!(PL_TABLE.len(), EN_TABLE.len());
        assert_eq!(sanitize_code("pl"), PL);
        assert_eq!(sanitize_code("pl-PL"), PL);
        assert_eq!(Lang::from_code("pl_PL.UTF-8"), Lang::Pl);
        assert_eq!(Lang::from_code("pls"), Lang::En);
    }

    #[test]
    fn placeholders_are_filled_after_translation() {
        assert_eq!(
            trf_in(Lang::En, "Conta não encontrada: {0}", &[&"acct-1"]),
            "Account not found: acct-1"
        );
        assert_eq!(
            trf_in(
                Lang::PtBr,
                "{0} {1} acima do limite de 500 MB",
                &[&2, &"arquivos"]
            ),
            "2 arquivos acima do limite de 500 MB"
        );
    }

    #[test]
    fn codes_round_trip_and_unknown_means_english() {
        assert_eq!(Lang::from_code("en"), Lang::En);
        assert_eq!(Lang::from_code("EN-us"), Lang::En);
        assert_eq!(Lang::from_code("pt-BR"), Lang::PtBr);
        assert_eq!(Lang::from_code("fr"), Lang::En);
        assert_eq!(sanitize_code("zz"), EN);
        assert_eq!(sanitize_code("pt-BR"), PT_BR);
        assert_eq!(sanitize_code("en"), EN);
        assert_eq!(Lang::from_code("es"), Lang::Es);
        assert_eq!(sanitize_code("es"), ES);
    }

    #[test]
    fn os_locales_map_to_a_supported_language() {
        assert_eq!(Lang::from_code("pt_BR.UTF-8"), Lang::PtBr);
        assert_eq!(Lang::from_code("pt-PT"), Lang::PtBr);
        assert_eq!(Lang::from_code("pt"), Lang::PtBr);
        assert_eq!(Lang::from_code("en_US.UTF-8"), Lang::En);
        assert_eq!(Lang::from_code("ar-EG"), Lang::Ar);
        assert_eq!(Lang::from_code("id_ID.UTF-8"), Lang::Id);
        assert_eq!(Lang::from_code("ido"), Lang::En);
        assert_eq!(Lang::from_code("fr-FR"), Lang::En);
        assert_eq!(Lang::from_code("ptx"), Lang::En);
        assert_eq!(Lang::from_code("es_CL.UTF-8"), Lang::Es);
        assert_eq!(Lang::from_code("es-419"), Lang::Es);
        assert_eq!(Lang::from_code("es"), Lang::Es);
        assert_eq!(Lang::from_code("est"), Lang::En);
        assert_eq!(Lang::from_code(""), Lang::En);
    }

    #[test]
    fn the_table_has_no_duplicate_keys_and_keeps_placeholders() {
        for (i, (pt, en)) in EN_TABLE.iter().enumerate() {
            assert!(
                EN_TABLE[i + 1..].iter().all(|(other, _)| other != pt),
                "duplicate key {pt}"
            );
            for n in 0..4 {
                let ph = format!("{{{n}}}");
                assert_eq!(
                    pt.contains(&ph),
                    en.contains(&ph),
                    "placeholder {ph} in {pt}"
                );
            }
        }
    }

    /// Every `tr("…")` / `trf("…", …)` literal in the sources must have an English
    /// entry, so adding a string without translating it fails here.
    #[test]
    fn every_literal_has_an_english_entry() {
        let sources = [
            include_str!("accounts.rs"),
            include_str!("applock.rs"),
            include_str!("commands.rs"),
            include_str!("integration.rs"),
            include_str!("issues.rs"),
            include_str!("lock.rs"),
            include_str!("notify.rs"),
            include_str!("opener.rs"),
            include_str!("sessions.rs"),
            include_str!("settings.rs"),
            include_str!("tray.rs"),
            include_str!("update_service.rs"),
            include_str!("updater.rs"),
            include_str!("window.rs"),
            include_str!("biometric/macos.rs"),
        ];
        let mut missing = Vec::new();
        let mut found = 0;
        for src in sources {
            let mut rest = src;
            while let Some(i) = [rest.find("tr(\""), rest.find("trf(\"")]
                .into_iter()
                .flatten()
                .min()
            {
                let after = &rest[i..];
                let start = after.find('"').unwrap() + 1;
                let body = &after[start..];
                // Skip escaped quotes.
                let mut end = 0;
                let bytes = body.as_bytes();
                while end < bytes.len()
                    && !(bytes[end] == b'"' && (end == 0 || bytes[end - 1] != b'\\'))
                {
                    end += 1;
                }
                let lit = body[..end].replace("\\u{2026}", "…").replace("\\\"", "\"");
                // Only standalone calls: `tr(`/`trf(` not part of a longer identifier.
                let before = rest[..i].chars().last().unwrap_or(' ');
                if !(before.is_alphanumeric() || before == '_') {
                    found += 1;
                    if english(&lit).is_none() {
                        missing.push(lit);
                    }
                }
                rest = &after[start + end..];
            }
        }
        assert!(found > 20, "scanner found only {found} literals");
        assert!(missing.is_empty(), "no English entry for: {missing:#?}");
    }
}
