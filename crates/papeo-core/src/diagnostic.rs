//! Diagnóstico para suporte (spec 48): um relatório em texto, seguro para
//! colar num e-mail ou numa conversa.
//!
//! Três barreiras, cada uma com teste de "canário":
//!
//! 1. **Lista fechada** (R14): o relatório sai só de [`ReportInput`], montado
//!    campo a campo; nada de serializar `Settings` ou `Service`. Um campo
//!    novo nessas estruturas não entra aqui até ser copiado de propósito.
//! 2. **Códigos fixos** (R16): os erros recentes guardam só área, código da
//!    lista [`ErrorCode`] e horário; código desconhecido vira `unknown`.
//! 3. **Varredura final** (R15): [`scrub`] troca por `[removido]` o que
//!    casar com a identidade da pessoa e com padrões de endereço e caminho.
//!
//! As chaves e os valores de código são os mesmos em português e inglês
//! (R6): quem lê não depende do idioma de quem gerou.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::i18n::{Lang, Language};
use crate::probes::{Probe, ProbeState, ProbeView};
use crate::{
    Appearance, AttachmentMode, ComposeMode, LinkTarget, ModeChoice, NotificationPreview, Service,
    ServiceKind, Settings, VoiceCapture,
};

/// Primeira linha: versão do formato (R6).
pub const FORMAT_LINE: &str = "papeo-diagnostico 1";
/// Tamanho máximo do relatório (R20).
pub const MAX_BYTES: usize = 16 * 1024;
/// Contas listadas no máximo (R20).
pub const MAX_ACCOUNTS: usize = 50;
/// Erros recentes guardados e listados (R12, R18).
pub const MAX_ERRORS: usize = 30;
/// O que fica no lugar de um trecho removido pela varredura (R15).
pub const REMOVED: &str = "[removido]";

/// Área de um erro recente (R12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Updater,
    Mail,
    Pdf,
    Sync,
    Talk,
    Drive,
    Sheet,
    Site,
}

impl Area {
    pub fn code(self) -> &'static str {
        match self {
            Area::Updater => "updater",
            Area::Mail => "mail",
            Area::Pdf => "pdf",
            Area::Sync => "sync",
            Area::Talk => "talk",
            Area::Drive => "drive",
            Area::Sheet => "sheet",
            Area::Site => "site",
        }
    }
}

/// Código fixo de um erro (R12, R16). Só estes entram no relatório; um
/// texto qualquer vira [`ErrorCode::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    UpdateCheckFailed,
    UpdateInstallFailed,
    ImapOffline,
    ImapAuth,
    PdfWorkerFailed,
    SyncFailed,
    TalkOffline,
    TalkAuth,
    Unknown,
}

impl ErrorCode {
    const ALL: [ErrorCode; 9] = [
        ErrorCode::UpdateCheckFailed,
        ErrorCode::UpdateInstallFailed,
        ErrorCode::ImapOffline,
        ErrorCode::ImapAuth,
        ErrorCode::PdfWorkerFailed,
        ErrorCode::SyncFailed,
        ErrorCode::TalkOffline,
        ErrorCode::TalkAuth,
        ErrorCode::Unknown,
    ];

    pub fn code(self) -> &'static str {
        match self {
            ErrorCode::UpdateCheckFailed => "update-check-failed",
            ErrorCode::UpdateInstallFailed => "update-install-failed",
            ErrorCode::ImapOffline => "imap-offline",
            ErrorCode::ImapAuth => "imap-auth",
            ErrorCode::PdfWorkerFailed => "pdf-worker-failed",
            ErrorCode::SyncFailed => "sync-failed",
            ErrorCode::TalkOffline => "talk-offline",
            ErrorCode::TalkAuth => "talk-auth",
            ErrorCode::Unknown => "unknown",
        }
    }

    /// Código da lista conhecida; qualquer outro texto vira `unknown` (R16).
    pub fn parse(code: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|c| c.code() == code)
            .unwrap_or(ErrorCode::Unknown)
    }
}

/// Um erro recente: só área, código e horário (R16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorEvent {
    pub area: Area,
    pub code: ErrorCode,
    pub at: Instant,
}

/// Erros recentes na memória (R18): no máximo [`MAX_ERRORS`], o mais
/// antigo sai. Não vai para o disco, o backup nem a sincronização.
#[derive(Debug, Default)]
pub struct ErrorRing {
    events: VecDeque<ErrorEvent>,
}

impl ErrorRing {
    pub const fn new() -> Self {
        Self {
            events: VecDeque::new(),
        }
    }

    /// Guarda o evento; `code` fora da lista vira `unknown` (R16). O mesmo
    /// erro repetido em seguida (novas tentativas de uma conta sem rede) só
    /// atualiza o horário, para não tomar o lugar dos outros.
    pub fn push(&mut self, area: Area, code: &str, at: Instant) {
        let code = ErrorCode::parse(code);
        if let Some(last) = self.events.back_mut() {
            if last.area == area && last.code == code {
                last.at = at;
                return;
            }
        }
        if self.events.len() == MAX_ERRORS {
            self.events.pop_front();
        }
        self.events.push_back(ErrorEvent { area, code, at });
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Os eventos, mais novo primeiro, com há quantos minutos (R12).
    pub fn recent(&self, now: Instant) -> Vec<ErrorFact> {
        self.events
            .iter()
            .rev()
            .map(|e| ErrorFact {
                minutes_ago: minutes(now.saturating_duration_since(e.at)),
                area: e.area,
                code: e.code,
            })
            .collect()
    }
}

/// Minutos inteiros de uma duração.
pub fn minutes(d: Duration) -> u64 {
    d.as_secs() / 60
}

/// Erro como entra no relatório.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorFact {
    pub minutes_ago: u64,
    pub area: Area,
    pub code: ErrorCode,
}

/// Seção `app` (R7).
#[derive(Debug, Clone, Default)]
pub struct AppFacts {
    pub version: String,
    pub release: bool,
    pub uptime_minutes: u64,
}

/// Seção `sistema` (R8). As versões vêm do sistema e passam por
/// [`clean_value`].
#[derive(Debug, Clone)]
pub struct SystemFacts {
    pub os: &'static str,
    pub os_version: String,
    pub arch: &'static str,
    pub webview: String,
    pub lang: Lang,
    /// Tema efetivo: `Some(true)` escuro; `None` desconhecido.
    pub dark: Option<bool>,
}

/// Seção `config` (R9): só estas preferências, copiadas uma a uma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFacts {
    pub close_to_tray: bool,
    pub start_hidden: bool,
    pub notification_preview: &'static str,
    pub protect_screen: bool,
    pub lock_enabled: bool,
    pub appearance: &'static str,
    pub update_check: bool,
    pub update_auto: bool,
    pub reload_above_mb: u32,
    pub open_links: &'static str,
    pub attachments: &'static str,
    pub voice_capture: &'static str,
    pub mode: &'static str,
    pub sleep_outside_mode: bool,
    pub account_frame: bool,
    pub diagnostics: bool,
    pub mail_compose: &'static str,
    pub mail_undo_secs: u8,
    pub silence_summary: bool,
    pub usage_tracking: bool,
    pub language: &'static str,
}

impl ConfigFacts {
    /// Cópia campo a campo (R14): `downloads_dir`, `quick_replies`,
    /// `annotation_author`, horários e cartões nunca entram.
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            close_to_tray: s.close_to_tray,
            start_hidden: s.start_hidden,
            notification_preview: match s.notification_preview {
                NotificationPreview::Full => "full",
                NotificationPreview::Sender => "sender",
                NotificationPreview::Hidden => "hidden",
            },
            protect_screen: s.protect_screen,
            lock_enabled: s.lock.enabled,
            appearance: match s.appearance {
                Appearance::System => "system",
                Appearance::Light => "light",
                Appearance::Dark => "dark",
                Appearance::Oled => "oled",
            },
            update_check: s.updates.check,
            update_auto: s.updates.auto_install(),
            reload_above_mb: s.reload_above_mb,
            open_links: match s.open_links {
                LinkTarget::Browser => "browser",
                LinkTarget::Preview => "preview",
            },
            attachments: match s.attachments {
                AttachmentMode::Save => "save",
                AttachmentMode::Preview => "preview",
            },
            voice_capture: match s.voice_capture {
                VoiceCapture::Instant => "instant",
                VoiceCapture::Enhanced => "enhanced",
                VoiceCapture::Clean => "clean",
            },
            mode: match s.mode {
                ModeChoice::All => "all",
                ModeChoice::Work => "work",
                ModeChoice::Personal => "personal",
                ModeChoice::Auto => "auto",
            },
            sleep_outside_mode: s.sleep_outside_mode,
            account_frame: s.account_frame,
            diagnostics: s.diagnostics,
            mail_compose: match s.mail_compose {
                ComposeMode::Tab => "tab",
                ComposeMode::Window => "window",
            },
            mail_undo_secs: s.mail_undo_secs,
            silence_summary: s.silence_summary,
            usage_tracking: s.usage_tracking,
            language: match s.language {
                Language::System => "system",
                Language::Pt => "pt",
                Language::En => "en",
            },
        }
    }
}

/// Estado do site de uma conta (R10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteState {
    Ok,
    Sleeping,
    LoggedOut,
    Unresponsive,
}

/// Código do estado do e-mail ou do Talk, sem o texto de detalhe (R10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailState {
    Connecting,
    Ok,
    Offline,
    Auth,
    NoPassword,
}

/// O que o app sabe da conta agora (fora do `Service`).
#[derive(Debug, Clone, Default)]
pub struct AccountRuntime {
    pub loaded: bool,
    pub state: Option<SiteState>,
    pub detached: bool,
    pub reader: bool,
    pub mail: Option<MailState>,
    /// Memória em bytes, se medida.
    pub memory_bytes: Option<u64>,
    pub probes: Vec<ProbeView>,
}

/// Uma conta como entra no relatório (R10): nada de nome, `id`, sessão,
/// endereço, cor ou emoji.
#[derive(Debug, Clone)]
pub struct AccountFacts {
    pub kind: ServiceKind,
    pub notifications: bool,
    pub muted: bool,
    pub runtime: AccountRuntime,
}

impl AccountFacts {
    /// Do `Service`, só o tipo, as notificações e o silêncio (R14).
    pub fn new(service: &Service, now_secs: u64, runtime: AccountRuntime) -> Self {
        Self {
            kind: service.kind,
            notifications: service.notifications,
            muted: service.muted_until.is_some_and(|u| u > now_secs),
            runtime,
        }
    }
}

/// Resultado da última consulta de atualização (R11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateCheck {
    #[default]
    Never,
    Ok,
    Failed(ErrorCode),
}

/// Seção `atualizacoes` (R11).
#[derive(Debug, Clone, Default)]
pub struct UpdateFacts {
    pub last: UpdateCheck,
    pub minutes_ago: Option<u64>,
    pub available: bool,
}

/// Tudo o que pode entrar no relatório (R14).
#[derive(Debug, Clone)]
pub struct ReportInput {
    pub app: AppFacts,
    pub system: SystemFacts,
    pub config: ConfigFacts,
    pub accounts: Vec<AccountFacts>,
    pub updates: UpdateFacts,
    pub errors: Vec<ErrorFact>,
}

fn yes(b: bool) -> &'static str {
    if b {
        "sim"
    } else {
        "nao"
    }
}

/// Valor vindo do sistema (versões): só ASCII imprimível sem separadores de
/// endereço ou caminho, até 40 caracteres.
pub fn clean_value(raw: &str) -> String {
    let out: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ' ' | '(' | ')' | '-' | '_'))
        .take(40)
        .collect();
    let out = out.trim();
    if out.is_empty() {
        "desconhecido".into()
    } else {
        out.into()
    }
}

fn kind_code(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::Whatsapp => "whatsapp",
        ServiceKind::Telegram => "telegram",
        ServiceKind::Discord => "discord",
        ServiceKind::Gmail => "gmail",
        ServiceKind::Outlook => "outlook",
        ServiceKind::Email => "email",
        ServiceKind::Custom => "custom",
        ServiceKind::Slack => "slack",
        ServiceKind::Teams => "teams",
        ServiceKind::Nextcloud => "nextcloud",
    }
}

fn site_code(s: SiteState) -> &'static str {
    match s {
        SiteState::Ok => "ok",
        SiteState::Sleeping => "sleeping",
        SiteState::LoggedOut => "loggedOut",
        SiteState::Unresponsive => "unresponsive",
    }
}

fn mail_code(s: MailState) -> &'static str {
    match s {
        MailState::Connecting => "connecting",
        MailState::Ok => "ok",
        MailState::Offline => "offline",
        MailState::Auth => "auth",
        MailState::NoPassword => "noPassword",
    }
}

fn probe_code(p: Probe) -> &'static str {
    match p {
        Probe::List => "list",
        Probe::Search => "search",
        Probe::Header => "header",
        Probe::Composer => "composer",
        Probe::Inbox => "inbox",
        Probe::Subject => "subject",
    }
}

fn probe_state_code(s: ProbeState) -> &'static str {
    match s {
        ProbeState::Found => "found",
        ProbeState::Missing => "missing",
        ProbeState::Broken => "broken",
        ProbeState::Unknown => "unknown",
    }
}

/// Memória em MB arredondada para 10.
fn round_mb(bytes: u64) -> u64 {
    let mb = bytes / (1024 * 1024);
    (mb + 5) / 10 * 10
}

struct Out(String);

impl Out {
    fn line(&mut self, key: &str, value: impl std::fmt::Display) {
        use std::fmt::Write;
        let _ = writeln!(self.0, "{key}={value}");
    }

    fn section(&mut self, name: &str) {
        self.0.push('\n');
        self.0.push('[');
        self.0.push_str(name);
        self.0.push_str("]\n");
    }
}

/// Monta o relatório com as primeiras `shown` contas.
fn build_with(input: &ReportInput, shown: usize) -> String {
    let mut o = Out(String::with_capacity(4096));
    o.0.push_str(FORMAT_LINE);
    o.0.push('\n');

    o.section("app");
    o.line("versao", clean_value(&input.app.version));
    o.line(
        "build",
        if input.app.release {
            "release"
        } else {
            "desenvolvimento"
        },
    );
    o.line("aberto_min", input.app.uptime_minutes);

    let s = &input.system;
    o.section("sistema");
    o.line("so", s.os);
    o.line("so_versao", clean_value(&s.os_version));
    o.line("arquitetura", s.arch);
    o.line("webview", clean_value(&s.webview));
    o.line(
        "idioma",
        match s.lang {
            Lang::Pt => "pt",
            Lang::En => "en",
        },
    );
    o.line(
        "aparencia",
        match s.dark {
            Some(true) => "escuro",
            Some(false) => "claro",
            None => "desconhecido",
        },
    );

    let c = &input.config;
    o.section("config");
    o.line("fechar_para_bandeja", yes(c.close_to_tray));
    o.line("abrir_escondido", yes(c.start_hidden));
    o.line("previa_notificacao", c.notification_preview);
    o.line("proteger_tela", yes(c.protect_screen));
    o.line("bloqueio", yes(c.lock_enabled));
    o.line("aparencia", c.appearance);
    o.line("verificar_atualizacoes", yes(c.update_check));
    o.line("atualizar_sozinho", yes(c.update_auto));
    o.line("limite_memoria_mb", c.reload_above_mb);
    o.line("links", c.open_links);
    o.line("anexos", c.attachments);
    o.line("captura_voz", c.voice_capture);
    o.line("modo", c.mode);
    o.line("dormir_fora_do_modo", yes(c.sleep_outside_mode));
    o.line("moldura_conta", yes(c.account_frame));
    o.line("modo_diagnostico", yes(c.diagnostics));
    o.line("escrita_email", c.mail_compose);
    o.line("desfazer_envio_s", c.mail_undo_secs);
    o.line("resumo_silencio", yes(c.silence_summary));
    o.line("contagem_uso", yes(c.usage_tracking));
    o.line("idioma", c.language);

    o.section("contas");
    o.line("total", input.accounts.len());
    for (i, a) in input.accounts.iter().take(shown).enumerate() {
        let k = format!("conta{}", i + 1);
        let r = &a.runtime;
        o.line(&format!("{k}.tipo"), kind_code(a.kind));
        o.line(&format!("{k}.carregada"), yes(r.loaded));
        if let Some(state) = r.state {
            o.line(&format!("{k}.estado"), site_code(state));
        }
        o.line(&format!("{k}.notificacoes"), yes(a.notifications));
        o.line(&format!("{k}.silenciada"), yes(a.muted));
        o.line(&format!("{k}.janela_separada"), yes(r.detached));
        o.line(&format!("{k}.leitor"), yes(r.reader));
        if let Some(mail) = r.mail {
            o.line(&format!("{k}.email"), mail_code(mail));
        }
        if let Some(bytes) = r.memory_bytes {
            o.line(&format!("{k}.memoria_mb"), round_mb(bytes));
        }
        if !r.probes.is_empty() {
            let probes: Vec<String> = r
                .probes
                .iter()
                .map(|p| format!("{}:{}", probe_code(p.probe), probe_state_code(p.state)))
                .collect();
            o.line(&format!("{k}.pontos"), probes.join(","));
        }
    }
    let omitted = input.accounts.len().saturating_sub(shown);
    if omitted > 0 {
        o.line("omitidas", omitted);
    }

    let u = &input.updates;
    o.section("atualizacoes");
    match u.last {
        UpdateCheck::Never => o.line("ultima", "nunca"),
        UpdateCheck::Ok => o.line("ultima", "ok"),
        UpdateCheck::Failed(code) => o.line("ultima", format!("falhou:{}", code.code())),
    }
    if let Some(m) = u.minutes_ago {
        o.line("ha_min", m);
    }
    o.line("nova_versao", yes(u.available));

    o.section("erros");
    let errors: Vec<&ErrorFact> = input.errors.iter().take(MAX_ERRORS).collect();
    o.line("total", errors.len());
    for (i, e) in errors.iter().enumerate() {
        o.line(
            &format!("erro{}", i + 1),
            format!(
                "{} {} ha_min:{}",
                e.area.code(),
                e.code.code(),
                e.minutes_ago
            ),
        );
    }
    o.0
}

/// O relatório (R6–R12), com até [`MAX_ACCOUNTS`] contas e no máximo
/// [`MAX_BYTES`] (R20): se passar, saem contas do fim (`omitidas=N`).
pub fn build(input: &ReportInput) -> String {
    let mut shown = input.accounts.len().min(MAX_ACCOUNTS);
    loop {
        let text = build_with(input, shown);
        if text.len() <= MAX_BYTES || shown == 0 {
            return text;
        }
        shown -= 1;
    }
}

/// Palavras que o próprio relatório usa (chaves e códigos). Uma conta
/// chamada "Gmail" ou "ok" não apaga o `tipo=gmail` nem o `estado=ok`: a
/// palavra já é pública. `vocabulary_covers_report` confere a lista.
const VOCAB: &[&str] = &[
    "papeo-diagnostico",
    "app",
    "versao",
    "build",
    "release",
    "desenvolvimento",
    "aberto_min",
    "sistema",
    "so",
    "so_versao",
    "arquitetura",
    "webview",
    "idioma",
    "aparencia",
    "escuro",
    "claro",
    "desconhecido",
    "config",
    "fechar_para_bandeja",
    "abrir_escondido",
    "previa_notificacao",
    "proteger_tela",
    "bloqueio",
    "verificar_atualizacoes",
    "atualizar_sozinho",
    "limite_memoria_mb",
    "links",
    "anexos",
    "captura_voz",
    "modo",
    "dormir_fora_do_modo",
    "moldura_conta",
    "modo_diagnostico",
    "escrita_email",
    "desfazer_envio_s",
    "resumo_silencio",
    "contagem_uso",
    "contas",
    "total",
    "tipo",
    "carregada",
    "estado",
    "notificacoes",
    "silenciada",
    "janela_separada",
    "leitor",
    "email",
    "memoria_mb",
    "pontos",
    "omitidas",
    "atualizacoes",
    "ultima",
    "nunca",
    "falhou",
    "ha_min",
    "nova_versao",
    "erros",
    "sim",
    "nao",
    // Opções.
    "full",
    "sender",
    "hidden",
    "system",
    "light",
    "dark",
    "oled",
    "browser",
    "preview",
    "save",
    "instant",
    "enhanced",
    "clean",
    "all",
    "work",
    "personal",
    "auto",
    "tab",
    "window",
    "pt",
    "en",
    // Sistema.
    "macos",
    "windows",
    "linux",
    "x86_64",
    "aarch64",
    "webview2",
    "webkit",
    // Contas.
    "whatsapp",
    "telegram",
    "discord",
    "gmail",
    "outlook",
    "custom",
    "slack",
    "teams",
    "nextcloud",
    "ok",
    "sleeping",
    "loggedout",
    "unresponsive",
    "connecting",
    "offline",
    "auth",
    "nopassword",
    "list",
    "search",
    "header",
    "composer",
    "inbox",
    "subject",
    "found",
    "missing",
    "broken",
    "unknown",
    // Erros.
    "updater",
    "mail",
    "pdf",
    "sync",
    "talk",
    "drive",
    "sheet",
    "site",
    "update-check-failed",
    "update-install-failed",
    "imap-offline",
    "imap-auth",
    "pdf-worker-failed",
    "sync-failed",
    "talk-offline",
    "talk-auth",
];

/// O que a varredura procura além dos padrões (R15): nomes do usuário e do
/// computador, pasta pessoal, pasta de downloads e tudo das contas (nome,
/// `id`, sessão, endereços, usuários, servidores). Só existe durante a
/// varredura; nunca é guardada.
#[derive(Debug, Default)]
pub struct Identity {
    words: Vec<String>,
}

impl Identity {
    pub fn new() -> Self {
        Self::default()
    }

    /// Acrescenta um valor. Curto demais (menos de 3 caracteres), só
    /// números e pontuação, ou palavra do próprio relatório: ignorado.
    pub fn add(&mut self, value: &str) {
        let v = value.trim();
        if v.chars().count() < 3 || !v.chars().any(char::is_alphabetic) {
            return;
        }
        let lower = v.to_lowercase();
        // Chaves numeradas do próprio relatório (`conta1`, `erro12`).
        let numbered = ["conta", "erro"].iter().any(|p| {
            lower
                .strip_prefix(p)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        });
        if numbered || VOCAB.contains(&lower.as_str()) || self.words.contains(&lower) {
            return;
        }
        self.words.push(lower);
    }

    /// Endereço de e-mail ou usuário: o todo, a parte local e o domínio.
    pub fn add_address(&mut self, value: &str) {
        self.add(value);
        if let Some((local, domain)) = value.trim().rsplit_once('@') {
            self.add(local);
            self.add(domain);
        }
    }

    /// URL ou servidor: o todo e o nome do servidor.
    pub fn add_url(&mut self, value: &str) {
        self.add(value);
        let host = url::Url::parse(value.trim())
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned));
        if let Some(host) = host {
            self.add(&host);
        }
    }

    /// Caminho: o todo e cada parte (pasta com o nome da pessoa).
    pub fn add_path(&mut self, value: &str) {
        self.add(value);
        for part in value.split(['/', '\\']) {
            self.add(part);
        }
    }
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

/// Trechos `[início, fim)` de `hay` iguais a `needle` (sem diferenciar caixa
/// ASCII) e cercados por fronteira de palavra.
fn find_word(hay: &[u8], needle: &[u8], out: &mut Vec<(usize, usize)>) {
    if needle.is_empty() || needle.len() > hay.len() {
        return;
    }
    let first_word = is_word_byte(needle[0]);
    let last_word = is_word_byte(needle[needle.len() - 1]);
    for i in 0..=hay.len() - needle.len() {
        if !hay[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            continue;
        }
        let end = i + needle.len();
        let left_ok = !first_word || i == 0 || !is_word_byte(hay[i - 1]);
        let right_ok = !last_word || end == hay.len() || !is_word_byte(hay[end]);
        if left_ok && right_ok {
            out.push((i, end));
        }
    }
}

fn email_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    for (at, _) in b.iter().enumerate().filter(|(_, c)| **c == b'@') {
        let mut start = at;
        while start > 0 && local(b[start - 1]) {
            start -= 1;
        }
        let mut end = at + 1;
        while end < b.len() && domain(b[end]) {
            end += 1;
        }
        let dom = &b[at + 1..end];
        if start < at && dom.len() >= 3 && dom.iter().skip(1).any(|c| *c == b'.') {
            out.push((start, end));
        }
    }
}

/// Até o fim do trecho (espaço, aspas ou sinais que não entram em URL).
fn stop(b: &[u8], mut end: usize) -> usize {
    while end < b.len() && !b[end].is_ascii_whitespace() && !b"\"'<>".contains(&b[end]) {
        end += 1;
    }
    end
}

fn url_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    let mut i = 0;
    while i + 3 <= b.len() {
        if &b[i..i + 3] == b"://" {
            let mut start = i;
            while start > 0
                && (b[start - 1].is_ascii_alphanumeric() || b"+.-".contains(&b[start - 1]))
            {
                start -= 1;
            }
            let end = stop(b, i + 3);
            if start < i {
                out.push((start, end));
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
}

/// Até o fim da linha: um caminho pode ter espaços ("C:\Users\Ana Souza").
fn line_end(b: &[u8], mut end: usize) -> usize {
    while end < b.len() && b[end] != b'\n' && b[end] != b'\r' && !b"\"'<>|".contains(&b[end]) {
        end += 1;
    }
    end
}

fn path_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    const UNIX: [&[u8]; 6] = [
        b"/Users/",
        b"/home/",
        b"/Volumes/",
        b"/private/",
        b"/var/folders/",
        b"~/",
    ];
    for i in 0..b.len() {
        let prev_word = i > 0 && b[i - 1].is_ascii_alphanumeric();
        // C:\ ou C:/
        let drive = !prev_word
            && i + 3 <= b.len()
            && b[i].is_ascii_alphabetic()
            && b[i + 1] == b':'
            && (b[i + 2] == b'\\' || b[i + 2] == b'/');
        let unc = i + 2 <= b.len() && &b[i..i + 2] == b"\\\\";
        let unix = UNIX.iter().any(|p| b[i..].starts_with(p));
        if drive || unc || unix {
            out.push((i, line_end(b, i)));
        }
    }
}

fn svc_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    for i in 0..b.len() {
        if !b[i..].starts_with(b"svc-") || (i > 0 && b[i - 1].is_ascii_alphanumeric()) {
            continue;
        }
        let mut end = i + 4;
        while end < b.len() && b[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end - (i + 4) >= 4 {
            out.push((i, end));
        }
    }
}

/// `servidor:porta`, com servidor de pelo menos um ponto e uma letra (ou
/// `localhost`).
fn host_port_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    let host = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    for (colon, _) in b.iter().enumerate().filter(|(_, c)| **c == b':') {
        let mut end = colon + 1;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
        let digits = end - colon - 1;
        if digits == 0 || digits > 5 || (end < b.len() && b[end].is_ascii_alphanumeric()) {
            continue;
        }
        let mut start = colon;
        while start > 0 && host(b[start - 1]) {
            start -= 1;
        }
        let name = &b[start..colon];
        let named = (name.contains(&b'.') && name.iter().any(u8::is_ascii_alphabetic))
            || name.eq_ignore_ascii_case(b"localhost");
        if named {
            out.push((start, end));
        }
    }
}

fn ipv4_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    let edge = |c: u8| c.is_ascii_digit() || c == b'.';
    for i in 0..b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && edge(b[i - 1])) {
            continue;
        }
        let mut j = i;
        let mut ok = true;
        for part in 0..4 {
            let s = j;
            while j < b.len() && b[j].is_ascii_digit() && j - s < 4 {
                j += 1;
            }
            let n = &b[s..j];
            let value: u32 = std::str::from_utf8(n)
                .ok()
                .and_then(|t| t.parse().ok())
                .unwrap_or(999);
            if n.is_empty() || n.len() > 3 || value > 255 {
                ok = false;
                break;
            }
            if part < 3 {
                if j < b.len() && b[j] == b'.' {
                    j += 1;
                } else {
                    ok = false;
                    break;
                }
            }
        }
        if ok && (j == b.len() || !edge(b[j])) {
            out.push((i, j));
        }
    }
}

fn ipv6_ranges(b: &[u8], out: &mut Vec<(usize, usize)>) {
    let ch = |c: u8| c.is_ascii_hexdigit() || c == b':';
    let mut i = 0;
    while i < b.len() {
        if !ch(b[i]) || (i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b':')) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && ch(b[j]) {
            j += 1;
        }
        // Termina num IPv4 embutido (::ffff:1.2.3.4) ou em letra: fora.
        let bounded = j == b.len() || !(b[j].is_ascii_alphanumeric() || b[j] == b'.');
        let t = &b[i..j];
        let colons = t.iter().filter(|c| **c == b':').count();
        let groups_ok = t.split(|c| *c == b':').all(|g| g.len() <= 4);
        let hex = t.iter().any(u8::is_ascii_hexdigit);
        if bounded
            && hex
            && groups_ok
            && (colons >= 3 || (colons >= 2 && t.windows(2).any(|w| w == b"::")))
        {
            out.push((i, j));
        }
        i = j.max(i + 1);
    }
}

/// Troca por [`REMOVED`] o que casar com a identidade e com os padrões de
/// e-mail, URL, `servidor:porta`, IPv4/IPv6, caminho e `svc-<hex>` (R15).
/// Devolve o texto e quantos trechos saíram.
pub fn scrub(text: &str, identity: &Identity) -> (String, usize) {
    let b = text.as_bytes();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for w in &identity.words {
        find_word(b, w.as_bytes(), &mut ranges);
    }
    email_ranges(b, &mut ranges);
    url_ranges(b, &mut ranges);
    path_ranges(b, &mut ranges);
    svc_ranges(b, &mut ranges);
    host_port_ranges(b, &mut ranges);
    ipv4_ranges(b, &mut ranges);
    ipv6_ranges(b, &mut ranges);
    if ranges.is_empty() {
        return (text.to_owned(), 0);
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in ranges {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    // Fronteiras sempre em caractere inteiro (o texto pode vir da interface).
    let fix_start = |mut i: usize| {
        while i > 0 && !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let fix_end = |mut i: usize| {
        while i < text.len() && !text.is_char_boundary(i) {
            i += 1;
        }
        i
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut count = 0;
    for (s, e) in merged {
        let (s, e) = (fix_start(s).max(at), fix_end(e));
        if s >= e {
            continue;
        }
        out.push_str(&text[at..s]);
        out.push_str(REMOVED);
        at = e;
        count += 1;
    }
    out.push_str(&text[at..]);
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::MailAccount;
    use crate::talk::TalkAccount;
    use crate::QuickReply;

    const CANARY: &str = "canarioxyz";

    fn canary_service(i: usize, kind: ServiceKind) -> Service {
        let mut s = Service::new(
            ServiceKind::Whatsapp,
            Some(format!("{CANARY}nome{i}")),
            None,
        )
        .unwrap();
        s.kind = kind;
        s.id = format!("svc-{i:012x}");
        s.session = format!("{:032x}", 0xabcdef00u64 + i as u64);
        s.url = format!("https://{CANARY}{i}.example.com/chat");
        s.color = Some("#123456".into());
        s.emoji = Some("🐤".into());
        s.user_agent = Some(format!("{CANARY}-agent"));
        s.mail = Some(MailAccount {
            host: format!("imap.{CANARY}.com"),
            port: 993,
            user: format!("{CANARY}{i}@{CANARY}.com"),
            sleep_site: true,
            starttls: false,
            whole_inbox: false,
            auth: Default::default(),
            signature: format!("{CANARY} assinatura"),
            signature_html: format!("<b>{CANARY}</b>").into(),
            aliases: vec![format!("{CANARY}outro@{CANARY}.com")],
            rules: vec![crate::mail_rules::MailRule {
                from: format!("{CANARY}@{CANARY}.com"),
                to: String::new(),
                subject: format!("{CANARY} assunto"),
                folder: format!("{CANARY} pasta"),
                seen: true,
                flagged: false,
                enabled: true,
            }],
        });
        s.talk = Some(TalkAccount {
            server: format!("https://nuvem.{CANARY}.com"),
            user: format!("{CANARY}user"),
            uid: format!("{CANARY}uid"),
            site: false,
        });
        s
    }

    fn canary_settings() -> Settings {
        let mut s = Settings {
            downloads_dir: Some(format!("C:\\Users\\{CANARY}\\Downloads")),
            annotation_author: Some(format!("{CANARY} autor")),
            ..Settings::default()
        };
        s.quick_replies.push(QuickReply {
            shortcut: CANARY.into(),
            text: format!("{CANARY} texto"),
        });
        s
    }

    fn runtime() -> AccountRuntime {
        AccountRuntime {
            loaded: true,
            state: Some(SiteState::Ok),
            detached: false,
            reader: true,
            mail: Some(MailState::Offline),
            memory_bytes: Some(734 * 1024 * 1024),
            probes: vec![ProbeView {
                probe: Probe::List,
                state: ProbeState::Found,
            }],
        }
    }

    fn input(accounts: usize) -> ReportInput {
        let kinds = [
            ServiceKind::Whatsapp,
            ServiceKind::Gmail,
            ServiceKind::Nextcloud,
            ServiceKind::Email,
            ServiceKind::Custom,
        ];
        ReportInput {
            app: AppFacts {
                version: "0.22.1".into(),
                release: true,
                uptime_minutes: 42,
            },
            system: SystemFacts {
                os: "windows",
                os_version: "11 (26200)".into(),
                arch: "x86_64",
                webview: "webview2 131.0.2903.112".into(),
                lang: Lang::Pt,
                dark: Some(true),
            },
            config: ConfigFacts::from_settings(&canary_settings()),
            accounts: (0..accounts)
                .map(|i| {
                    AccountFacts::new(&canary_service(i, kinds[i % kinds.len()]), 0, runtime())
                })
                .collect(),
            updates: UpdateFacts {
                last: UpdateCheck::Failed(ErrorCode::UpdateCheckFailed),
                minutes_ago: Some(12),
                available: false,
            },
            errors: (0..40)
                .map(|i| ErrorFact {
                    minutes_ago: i,
                    area: Area::Mail,
                    code: ErrorCode::ImapOffline,
                })
                .collect(),
        }
    }

    #[test]
    fn report_has_only_listed_fields() {
        let text = build(&input(5));
        assert!(text.starts_with("papeo-diagnostico 1\n"));
        assert!(text.is_ascii());
        assert!(!text.to_lowercase().contains(CANARY), "{text}");
        for forbidden in ["svc-", "@", "://", "\\", "#123456", "example"] {
            assert!(!text.contains(forbidden), "{forbidden} em {text}");
        }
        for expected in [
            "versao=0.22.1",
            "build=release",
            "so=windows",
            "webview=webview2 131.0.2903.112",
            "aparencia=escuro",
            "bloqueio=nao",
            "previa_notificacao=full",
            "total=5",
            "conta1.tipo=whatsapp",
            "conta2.tipo=gmail",
            "conta1.email=offline",
            "conta1.memoria_mb=730",
            "conta1.pontos=list:found",
            "ultima=falhou:update-check-failed",
            "erro30=mail imap-offline ha_min:29",
        ] {
            assert!(text.contains(expected), "falta {expected} em {text}");
        }
        assert!(!text.contains("erro31="));
        // Chaves só da lista: cada linha é seção, cabeçalho ou chave conhecida.
        for line in text.lines().filter(|l| l.contains('=')) {
            let key = line.split('=').next().unwrap();
            let base = key.rsplit('.').next().unwrap();
            let base = base.trim_end_matches(|c: char| c.is_ascii_digit());
            assert!(
                VOCAB.contains(&base) || base == "conta" || base == "erro",
                "{key}"
            );
        }
    }

    #[test]
    fn vocabulary_covers_report() {
        let text = build(&input(5));
        for token in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
            if token.len() < 3 || !token.chars().any(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            let lower = token.to_lowercase();
            let base = lower.trim_end_matches(|c: char| c.is_ascii_digit());
            let known = VOCAB.contains(&lower.as_str())
                || VOCAB.contains(&base)
                || base == "conta"
                || base == "erro";
            assert!(known, "palavra fora do vocabulário: {token}");
        }
        // Uma identidade feita das próprias palavras do relatório não apaga nada.
        let mut id = Identity::new();
        for w in ["Gmail", "ok", "WhatsApp", "total", "sim"] {
            id.add(w);
        }
        assert_eq!(scrub(&text, &id).1, 0);
    }

    #[test]
    fn scrub_removes_email_url_host_ip_path_and_user() {
        let mut id = Identity::new();
        id.add("Ana Souza");
        id.add("ANA-PC");
        id.add_path("C:\\Users\\anasouza");
        id.add_address("ana@empresa.com.br");
        id.add_url("https://nuvem.empresa.com.br/nc");
        let text = "versao=1.2.3\n\
            a=Ana Souza escreveu\n\
            b=contato ana@empresa.com.br e x.y+z@w.io\n\
            c=veja https://site.com/a?b=c agora\n\
            d=imap.gmail.com:993 e localhost:1420\n\
            e=10.0.0.12 e 2001:db8::1 e fe80::1\n\
            f=C:\\Users\\anasouza\\Downloads\\arquivo com espaço.pdf\n\
            g=\\\\servidor\\pasta\n\
            h=/Users/ana/Library e /home/ana/x\n\
            i=conta svc-0a1b2c3d4e5f aberta\n\
            j=no ANA-PC e em nuvem.empresa.com.br\n\
            k=webview2 131.0.2903.112 e webkit 20620.1.16.11.6\n\
            l=erro1=mail imap-offline ha_min:12\n";
        let (out, n) = scrub(text, &id);
        for leak in [
            "Ana Souza",
            "ana@",
            "x.y+z",
            "site.com",
            "gmail.com",
            "localhost",
            "10.0.0.12",
            "2001:db8",
            "fe80",
            "anasouza",
            "servidor",
            "/Users",
            "/home",
            "svc-0a1b",
            "ANA-PC",
            "empresa",
            "espaço",
        ] {
            assert!(!out.contains(leak), "{leak} ficou em {out}");
        }
        for kept in [
            "versao=1.2.3",
            "131.0.2903.112",
            "20620.1.16.11.6",
            "erro1=mail imap-offline ha_min:12",
            "a=[removido] escreveu",
        ] {
            assert!(out.contains(kept), "{kept} sumiu de {out}");
        }
        assert!(n >= 13, "{n}: {out}");
    }

    #[test]
    fn scrub_is_case_insensitive_and_keeps_words_inside_others() {
        let mut id = Identity::new();
        id.add("Trabalho");
        id.add("whats");
        let (out, n) = scrub("a=TRABALHO\nb=whatsapp\n", &id);
        assert_eq!(out, "a=[removido]\nb=whatsapp\n");
        assert_eq!(n, 1);
    }

    #[test]
    fn unknown_error_code_becomes_unknown() {
        assert_eq!(ErrorCode::parse("imap-offline"), ErrorCode::ImapOffline);
        assert_eq!(
            ErrorCode::parse("Falha ao conectar em imap.x.com: senha"),
            ErrorCode::Unknown
        );
        assert_eq!(ErrorCode::parse(""), ErrorCode::Unknown);
        for code in ErrorCode::ALL {
            assert_eq!(ErrorCode::parse(code.code()), code);
            assert!(VOCAB.contains(&code.code()));
        }
    }

    #[test]
    fn report_stays_under_16_kb() {
        let text = build(&input(80));
        assert!(text.len() <= MAX_BYTES, "{}", text.len());
        assert!(text.contains("total=80"));
        assert!(text.contains("omitidas="));
        assert!(!text.contains("conta51."));
        let small = build(&input(20));
        assert!(!small.contains("omitidas="));
        assert!(small.contains("conta20.tipo"));
    }

    #[test]
    fn repeated_error_only_refreshes_time() {
        let mut ring = ErrorRing::default();
        let start = Instant::now();
        ring.push(Area::Sync, "sync-failed", start);
        for i in 0..50u64 {
            ring.push(
                Area::Mail,
                "imap-offline",
                start + Duration::from_secs(i * 60),
            );
        }
        assert_eq!(ring.len(), 2);
        let recent = ring.recent(start + Duration::from_secs(49 * 60));
        assert_eq!(recent[0].minutes_ago, 0);
        assert_eq!(recent[1].code, ErrorCode::SyncFailed);
    }

    #[test]
    fn numbered_report_keys_are_not_redacted() {
        let mut id = Identity::new();
        id.add("conta1");
        id.add("ERRO12");
        id.add("contabil");
        assert_eq!(id.words, vec!["contabil".to_string()]);
    }

    #[test]
    fn ring_keeps_30_newest() {
        let mut ring = ErrorRing::default();
        let start = Instant::now();
        for i in 0..45u64 {
            let code = if i % 2 == 0 {
                "sync-failed"
            } else {
                "pdf-worker-failed"
            };
            ring.push(Area::Sync, code, start + Duration::from_secs(i * 60));
        }
        assert_eq!(ring.len(), MAX_ERRORS);
        let recent = ring.recent(start + Duration::from_secs(44 * 60));
        assert_eq!(recent.len(), MAX_ERRORS);
        // Mais novo primeiro; o mais antigo guardado é o 15.
        assert_eq!(recent[0].minutes_ago, 0);
        assert_eq!(recent[MAX_ERRORS - 1].minutes_ago, 29);
    }

    #[test]
    fn record_never_stores_text() {
        let mut ring = ErrorRing::default();
        ring.push(
            Area::Mail,
            "Falha em ana@empresa.com: C:\\Users\\ana",
            Instant::now(),
        );
        let fact = ring.recent(Instant::now())[0];
        assert_eq!(fact.code, ErrorCode::Unknown);
        // O evento só tem área, código fixo e horário.
        let debug = format!("{:?}", ring);
        assert!(!debug.contains("ana"), "{debug}");
    }

    #[test]
    fn config_never_carries_free_text() {
        let c = ConfigFacts::from_settings(&canary_settings());
        assert!(!format!("{c:?}").contains(CANARY));
    }
}
