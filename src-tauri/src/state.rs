//! Estado compartilhado do app e publicação para a interface.
//!
//! Regra de concorrência: nunca segure o lock do estado enquanto chama algo
//! que espera a thread principal (`add_child`, `is_focused`, `with_webview`
//! com espera de resposta…). Callbacks da thread principal (título da
//! página, permissões, downloads) também pegam este lock.

use papeo_core::i18n::tr;
use papeo_core::{Config, Mode, ModeChoice, ModeOverride, Organizer, Service, Settings};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub const MAIN_WINDOW: &str = "main";
pub const UI_WEBVIEW: &str = "ui";
pub const STATE_EVENT: &str = "papeo://state";
/// Comandos do menu nativo (só macOS) para a interface.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const COMMAND_EVENT: &str = "papeo://command";
pub const DOWNLOAD_EVENT: &str = "papeo://download";

/// Sem sinal de vida do serviço visível por este tempo = "não responde".
pub const UNRESPONSIVE_AFTER: Duration = Duration::from_secs(75);
const MAX_DOWNLOADS: usize = 20;
/// Conversas recentes guardadas (só na memória, somem ao fechar o app).
const MAX_RECENT: usize = 8;
/// Mensagens guardadas por conversa.
const MAX_MESSAGES: usize = 6;

/// Área (em pixels lógicos, relativa à janela) onde o serviço ativo aparece.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for Area {
    fn default() -> Self {
        Self {
            x: 260.0,
            y: 56.0,
            width: 1020.0,
            height: 764.0,
        }
    }
}

/// Largura do divisor entre os painéis da tela dividida (px lógicos).
pub const SPLIT_GAP: f64 = 6.0;
/// Faixa no alto de cada painel (marca qual está em foco), fora da webview.
pub const SPLIT_BAR: f64 = 3.0;
/// Painéis no máximo (spec 44, R5).
pub const SPLIT_MAX_PANES: usize = 3;
/// Fração mínima de cada painel (spec 44, R6).
const SPLIT_MIN_SHARE: f64 = 0.2;
/// Tamanho mínimo de um painel: largura em colunas, altura em linhas.
const SPLIT_MIN_COL: f64 = 320.0;
const SPLIT_MIN_ROW: f64 = 240.0;

/// Orientação da tela dividida (spec 44, R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitDir {
    /// Lado a lado.
    Columns,
    /// Um sobre o outro.
    Rows,
}

/// Onde pôr uma conta ao dividir (botão, menu ou arraste).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl SplitSide {
    pub fn dir(self) -> SplitDir {
        match self {
            Self::Left | Self::Right => SplitDir::Columns,
            Self::Top | Self::Bottom => SplitDir::Rows,
        }
    }

    /// Antes dos outros painéis (à esquerda ou em cima).
    pub fn front(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

/// Tela dividida (specs 30 e 44): 2 ou 3 contas em colunas ou linhas;
/// `active` é sempre uma delas (a em foco).
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub dir: SplitDir,
    /// Contas na ordem da tela (esquerda→direita ou cima→baixo).
    pub panes: Vec<String>,
    /// Fração acumulada até cada divisor (`panes.len() - 1` valores).
    pub ratios: Vec<f64>,
}

/// A tela dividida como a interface a vê (`Snapshot.split`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SplitView {
    pub dir: SplitDir,
    pub panes: Vec<String>,
    pub ratios: Vec<f64>,
    /// A área é pequena demais: só o painel em foco aparece (R12).
    pub collapsed: bool,
}

impl Split {
    pub fn new(dir: SplitDir, panes: Vec<String>, ratios: &[f64]) -> Self {
        let ratios = Self::fit_ratios(ratios, panes.len());
        Self { dir, panes, ratios }
    }

    pub fn has(&self, id: &str) -> bool {
        self.panes.iter().any(|p| p == id)
    }

    pub fn index(&self, id: &str) -> Option<usize> {
        self.panes.iter().position(|p| p == id)
    }

    /// Divisão igual para `n` painéis.
    pub fn equal(n: usize) -> Vec<f64> {
        (1..n.max(1)).map(|i| i as f64 / n as f64).collect()
    }

    /// Proporções pedidas, validadas para `n` painéis (R6, R19): número
    /// certo de valores finitos, com cada painel em pelo menos 20%; senão,
    /// a divisão igual.
    pub fn fit_ratios(ratios: &[f64], n: usize) -> Vec<f64> {
        if ratios.len() + 1 != n || ratios.iter().any(|r| !r.is_finite()) {
            return Self::equal(n);
        }
        Self::clamp_shares(ratios, SPLIT_MIN_SHARE)
    }

    /// Cada painel com pelo menos `min` (fração): da esquerda para a
    /// direita, cada divisor fica entre o anterior + `min` e o espaço de que
    /// os painéis seguintes precisam.
    fn clamp_shares(ratios: &[f64], min: f64) -> Vec<f64> {
        let n = ratios.len() + 1;
        if min * n as f64 > 1.0 {
            return Self::equal(n);
        }
        let mut prev = 0.0;
        ratios
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let hi = 1.0 - (n - 1 - i) as f64 * min;
                let r = r.max(prev + min).min(hi);
                prev = r;
                r
            })
            .collect()
    }

    /// Comprimento total no eixo da divisão.
    fn length(&self, area: Area) -> f64 {
        match self.dir {
            SplitDir::Columns => area.width,
            SplitDir::Rows => area.height,
        }
    }

    fn min_px(&self) -> f64 {
        match self.dir {
            SplitDir::Columns => SPLIT_MIN_COL,
            SplitDir::Rows => SPLIT_MIN_ROW,
        }
    }

    /// A área não comporta o leiaute (R12): falta espaço para o mínimo de
    /// cada painel mais os divisores.
    pub fn collapsed(&self, area: Area) -> bool {
        let n = self.panes.len() as f64;
        self.length(area) < n * self.min_px() + (n - 1.0) * SPLIT_GAP
    }

    /// Proporções valendo na área: as guardadas, com o mínimo em pixels de
    /// cada painel (R6).
    pub fn clamp_ratios(&self, area: Area) -> Vec<f64> {
        let n = self.panes.len();
        let usable = (self.length(area) - SPLIT_GAP * (n as f64 - 1.0)).max(1.0);
        let min = SPLIT_MIN_SHARE.max(self.min_px() / usable);
        let ratios = Self::fit_ratios(&self.ratios, n);
        if min * n as f64 > 1.0 {
            ratios
        } else {
            Self::clamp_shares(&ratios, min)
        }
    }

    /// Retângulos de cada painel dentro da área do conteúdo, na ordem de
    /// `panes`. O mesmo cálculo está em `App.svelte` (`paneRects`): o
    /// divisor `i` começa em `round(útil × ratios[i]) + i × SPLIT_GAP`.
    pub fn rects(&self, area: Area) -> Vec<Area> {
        let n = self.panes.len();
        let len = self.length(area);
        let usable = (len - SPLIT_GAP * (n as f64 - 1.0)).max(0.0);
        let ratios = self.clamp_ratios(area);
        let mut out = Vec::with_capacity(n);
        let mut start = 0.0;
        for i in 0..n {
            let end = match ratios.get(i) {
                Some(r) => (usable * r).round() + i as f64 * SPLIT_GAP,
                None => len,
            };
            let size = (end - start).max(0.0);
            out.push(match self.dir {
                SplitDir::Columns => Area {
                    x: area.x + start,
                    y: area.y + SPLIT_BAR,
                    width: size,
                    height: (area.height - SPLIT_BAR).max(1.0),
                },
                SplitDir::Rows => Area {
                    x: area.x,
                    y: area.y + start + SPLIT_BAR,
                    width: area.width,
                    height: (size - SPLIT_BAR).max(1.0),
                },
            });
            start = end + SPLIT_GAP;
        }
        out
    }

    /// Tira um painel e redistribui as proporções entre os que ficam.
    pub fn remove(&mut self, index: usize) {
        if index >= self.panes.len() {
            return;
        }
        let mut shares = self.shares();
        shares.remove(index);
        self.panes.remove(index);
        let total: f64 = shares.iter().sum();
        let mut acc = 0.0;
        let ratios: Vec<f64> = shares
            .iter()
            .take(shares.len().saturating_sub(1))
            .map(|s| {
                acc += s / total.max(f64::EPSILON);
                acc
            })
            .collect();
        self.ratios = Self::fit_ratios(&ratios, self.panes.len());
    }

    /// Fração de cada painel.
    fn shares(&self) -> Vec<f64> {
        let mut prev = 0.0;
        let mut out: Vec<f64> = self
            .ratios
            .iter()
            .map(|r| {
                let s = r - prev;
                prev = *r;
                s
            })
            .collect();
        out.push(1.0 - prev);
        out
    }

    pub fn view(&self, area: Area) -> SplitView {
        SplitView {
            dir: self.dir,
            panes: self.panes.clone(),
            ratios: self.ratios.clone(),
            collapsed: self.collapsed(area),
        }
    }
}

// Sinais de vida enviados pelo site (via `notification_shim.js`).
#[derive(Debug, Clone)]
pub struct Health {
    /// Apenas a navegação real termina o intervalo de restauração.
    pub page_loaded: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub created: Instant,
    pub last_beat: Option<Instant>,
    pub logged_out: bool,
    /// Último sinal de vida com chamada ou áudio/vídeo em curso.
    pub media_at: Option<Instant>,
    pub media_active: bool,
    pub has_draft: bool,
    /// Último sinal de vida com texto escrito e não enviado num campo da
    /// página (a instalação sozinha espera; spec 10, R11).
    pub draft_at: Option<Instant>,
    /// Pontos de apoio do site encontrados na página (spec 14).
    pub probes: papeo_core::probes::ProbeTracker,
}

impl Health {
    /// Recomeça a contagem de "não responde" (serviço voltou a ser exibido;
    /// enquanto escondido, o navegador pode atrasar os timers do site).
    pub fn grace(&mut self) {
        self.last_beat = Some(Instant::now());
    }

    pub fn new() -> Self {
        Self {
            page_loaded: Default::default(),
            created: Instant::now(),
            last_beat: None,
            logged_out: false,
            media_at: None,
            media_active: false,
            has_draft: false,
            draft_at: None,
            probes: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Downloading,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEntry {
    pub id: u64,
    pub service_id: String,
    pub file_name: String,
    #[serde(skip)]
    pub url: String,
    #[serde(skip)]
    pub path: PathBuf,
    pub state: DownloadState,
    /// Segundos Unix do início.
    pub at: u64,
}

/// Mensagem de uma conversa recente: recebida (notificação) ou enviada pelo
/// Papeo (resposta rápida). Só na memória: nunca vai para o disco.
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub body: String,
    /// Segundos Unix.
    pub at: u64,
    /// Enviada por você pelo Papeo.
    pub mine: bool,
}

#[derive(Debug, Clone)]
pub struct RecentChat {
    pub service_id: String,
    /// Nome da conversa (contato ou grupo), como veio na notificação.
    pub title: String,
    /// Chave estável da conversa quando o serviço tem uma: `talk:<token>`
    /// da sala do Talk (spec 43, R3). Duas salas de mesmo nome ficam
    /// separadas. Só na memória.
    pub key: Option<String>,
    /// Mais antiga primeiro.
    pub messages: VecDeque<ChatMessage>,
    /// Até quando a conversa foi vista (aberta com o Papeo na frente,
    /// aberta pela lista ou respondida pelo Papeo); segundos Unix.
    pub read_at: u64,
}

impl RecentChat {
    /// Tem mensagem recebida depois da última vez que foi vista.
    pub fn has_unread(&self) -> bool {
        self.messages.iter().any(|m| !m.mine && m.at > self.read_at)
    }
}

/// Segundos que a lista do site leva para mostrar o contador de uma
/// mensagem nova.
const LIST_GRACE_SECS: u64 = 10;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub body: String,
    pub at: u64,
    pub mine: bool,
}

/// Conversa recente como a interface e a barra de menus a veem, já com a
/// prévia escolhida aplicada.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentView {
    pub service_id: String,
    /// Nome para exibir (pode vir encurtado).
    pub title: String,
    /// Nome completo da conversa, para abrir e responder.
    pub chat: String,
    /// Última mensagem recebida (vazia com a prévia "só remetente").
    pub body: String,
    /// Última atividade.
    pub at: u64,
    /// Mensagens recentes, mais antiga primeiro (vazia com "só remetente").
    pub messages: Vec<MessageView>,
    /// Dá para responder daqui (WhatsApp/Telegram; Talk pela API).
    pub can_reply: bool,
    /// Como abrir e responder esta conversa exata: `talk:<token>` no Talk
    /// (spec 43); sem valor, pelo nome (`chat`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// Tem mensagem recebida depois da última vez que foi vista.
    pub unread: bool,
}

pub struct Inner {
    pub config: Config,
    pub active: Option<String>,
    /// Tela dividida; `None` = uma conta só.
    pub split: Option<Split>,
    /// Contas em janela separada (spec 32) e a que tem a janela em foco.
    pub detached: HashSet<String>,
    pub detached_focus: Option<String>,
    /// Janelas separadas escondidas pelo bloqueio.
    pub detached_hidden: bool,
    pub area: Area,
    /// Um modal da interface está aberto: a webview ativa fica oculta para não cobri-lo.
    pub overlay: bool,
    pub window_focused: bool,
    pub autostart: bool,
    pub last_used: HashMap<String, Instant>,
    /// Sites hibernados pela manutenção com avisos a cargo do IMAP.
    pub sleeping_mail: HashSet<String>,
    pub unread: HashMap<String, u32>,
    /// Serviços cuja página informa as não lidas (Gmail, Roundcube): o
    /// título deixa de valer (o Gmail tira o número ao abrir um e-mail).
    pub page_unread: HashSet<String>,
    pub last_notified: HashMap<String, Instant>,
    /// Última notificação mostrada com o app em segundo plano.
    pub last_notification: Option<(String, Instant)>,
    pub health: HashMap<String, Health>,
    /// Último recarregamento automático por excesso de memória.
    pub last_reload: HashMap<String, Instant>,
    pub downloads: VecDeque<DownloadEntry>,
    pub next_download_id: u64,
    pub recent: VecDeque<RecentChat>,
    /// Mensagens seguradas pelo não perturbe/horário silencioso (spec 17).
    pub silence: papeo_core::SilenceLog,
    /// Silêncio valendo na última conferência (`silence::check`).
    pub silence_active: bool,
    /// Resumo do último silêncio, até a pessoa fechar o cartão.
    pub silence_summary: Option<papeo_core::SilenceSummary>,
    /// Conversa a abrir assim que a página do serviço der sinal de vida
    /// (o serviço estava dormindo ou ainda carregando).
    pub pending_chat: HashMap<String, (String, bool)>,
    /// App bloqueado: webviews dos serviços ocultas até autenticar.
    pub locked: bool,
    /// O sistema oferece Touch ID/senha ou Windows Hello.
    pub system_auth: bool,
    /// Um pedido de autenticação (sistema ou PIN) está aberto.
    pub authenticating: bool,
    /// Depois de vários PINs errados, só aceita outra tentativa a partir daqui.
    pub pin_retry_at: Option<Instant>,
    /// Desde quando a janela está sem foco (para o bloqueio automático).
    pub unfocused_since: Option<Instant>,
    pub update: UpdateStatus,
    /// Última verificação de atualização (manual ou automática), em
    /// segundos Unix.
    pub update_checked: Option<u64>,
    /// Webviews da interface com algo escrito ou anexado e ainda não
    /// enviado: seguram a instalação sozinha (spec 10, R11).
    pub update_holds: HashSet<String>,
    /// Última instalação sozinha que falhou, em segundos Unix (R14).
    pub update_auto_failed: Option<u64>,
    /// Última tentativa de instalação sozinha que ficou para depois (R12).
    pub update_auto_tried: Option<u64>,
    /// Quedas de rede seguidas na instalação sozinha (R14).
    pub update_auto_net_fails: u8,
    /// Tarefas e anotações (`organizer.json`).
    pub organizer: Organizer,
    /// Conversa aberta em cada serviço, como o site informa.
    pub current_chat: HashMap<String, String>,
    /// `organizer.json` não pôde ser lido: nada é gravado por cima.
    pub organizer_error: Option<String>,
    /// Troca manual de modo feita no automático (até o expediente mudar).
    pub mode_override: Option<ModeOverride>,
    /// Avisos por IMAP de cada conta de e-mail que os usa.
    pub mail: HashMap<String, MailLive>,
    /// Operações interativas ainda aguardando cofre, conexão ou fila.
    mail_access: papeo_core::communication::MailAccess,
    /// Identidade permanente das mensagens em janela própria. Sobrevive ao
    /// PIN e à pausa do modo, mas não à troca e restauração do login.
    pub mail_windows: papeo_core::communication::MailAccess,
    /// Vigia do Talk pela API (spec 29): situação e não lidas, como no IMAP.
    pub talk: HashMap<String, MailLive>,
    /// WhatsApp pelo leitor (spec 52): situação da conexão e não lidas.
    pub wa: HashMap<String, MailLive>,
    /// Contas de e-mail com o leitor que o usuário pediu para ver no site
    /// (até voltar ao leitor).
    pub site_view: HashSet<String>,
    /// Contas de e-mail recém-adicionadas, ainda sem o IMAP: abrem na tela
    /// de configuração do leitor, não no site (até o usuário escolher).
    pub mail_setup: HashSet<String>,
}

/// Situação dos avisos por IMAP de uma conta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum MailStatus {
    Connecting,
    /// Conectado: contador e avisos vêm do IMAP.
    Ok,
    /// Sem conexão; tenta de novo sozinho.
    Offline {
        detail: String,
    },
    /// Usuário ou senha recusados; espera uma senha nova.
    Auth,
    /// Falta a senha neste computador (backup de outro, por exemplo).
    NoPassword,
}

#[derive(Debug, Clone)]
pub struct MailLive {
    pub status: MailStatus,
    /// Não lidas informadas pelo servidor.
    pub unread: u32,
    /// Vigia dono deste registro: um vigia antigo não o sobrescreve.
    pub generation: u64,
}

impl Inner {
    /// A conta abre no leitor de e-mail do Papeo (IMAP configurado), não no
    /// site. Sem senha ou com erro, o leitor mostra o problema e oferece o
    /// site.
    /// Na janela principal: a em foco ou outro painel da tela dividida.
    pub fn in_main(&self, id: &str) -> bool {
        self.active.as_deref() == Some(id) || self.split.as_ref().is_some_and(|s| s.has(id))
    }

    /// A conta aparece de fato na janela principal: a em foco ou um painel
    /// mostrado. Na divisão recolhida, os outros painéis seguem "na tela"
    /// para a hibernação (`in_main`), mas não contam como vistos: avisos e
    /// não lidas continuam (spec 44, R12/R14).
    pub fn shown_in_main(&self, id: &str) -> bool {
        self.pane_area(id).is_some()
    }

    /// A conta está à vista: na janela principal ou numa janela separada.
    pub fn on_screen(&self, id: &str) -> bool {
        self.in_main(id) || self.detached.contains(id)
    }

    /// A conta sai da tela (removida, hibernada, dados apagados, separada):
    /// só o painel dela sai (spec 44, R11); com um painel só, a divisão
    /// fecha. Se ela estava em foco, o painel vizinho fica em foco.
    pub fn leave_split(&mut self, id: &str) {
        let Some(split) = self.split.as_mut() else {
            return;
        };
        let Some(index) = split.index(id) else {
            return;
        };
        split.remove(index);
        let next = split.panes[index.min(split.panes.len() - 1)].clone();
        if split.panes.len() < 2 {
            self.split = None;
        }
        if self.active.as_deref() == Some(id) {
            self.active = Some(next);
        }
    }

    /// Onde a webview da conta aparece (se está à vista). Na divisão
    /// recolhida (R12), só a em foco, na área toda.
    pub fn pane_area(&self, id: &str) -> Option<Area> {
        match &self.split {
            Some(split) if split.has(id) => {
                if split.collapsed(self.area) {
                    return (self.active.as_deref() == Some(id)).then_some(self.area);
                }
                split.rects(self.area).get(split.index(id)?).copied()
            }
            _ => (self.active.as_deref() == Some(id)).then_some(self.area),
        }
    }

    pub fn mail_permit(
        &mut self,
        scope: &papeo_core::communication::Scope,
    ) -> Result<papeo_core::communication::MailPermit, String> {
        let s = self.service(&scope.id)?;
        if s.mail.is_none()
            || !self.reader(&scope.id)
            || !scope.permits(s, self.locked, self.current_mode().allows(s.context))
        {
            return Err(tr("Conta inválida.").into());
        }
        Ok(self.mail_access.grant(scope))
    }

    /// Sob o mesmo lock que muda o acesso, antes de devolver a mão a outro
    /// comando. Voltar ao mesmo modo nunca reativa um clique anterior.
    pub fn refresh_mail_access(&mut self) {
        self.mail_windows.retain(|scope| {
            self.config.services.iter().any(|s| {
                s.id == scope.id
                    && s.mail.is_some()
                    && *scope == papeo_core::communication::Scope::of(s)
            })
        });
        if self.mail_access.is_empty() {
            return;
        }
        let mode = self.current_mode();
        self.mail_access.retain(|scope| {
            !self.site_view.contains(&scope.id)
                && self.config.services.iter().any(|s| {
                    s.id == scope.id
                        && s.mail.is_some()
                        && scope.permits(s, self.locked, mode.allows(s.context))
                })
        });
    }

    pub fn reader(&self, id: &str) -> bool {
        !self.site_view.contains(id)
            && (self.mail_setup.contains(id)
                || self
                    .service(id)
                    .is_ok_and(|s| s.mail.is_some() || s.talk_reader() || s.wa_reader()))
    }

    pub fn new(config: Config) -> Self {
        let config_lock_enabled = config.settings.lock.enabled;
        // A espera entre tentativas continua depois de reabrir o app.
        let pin_retry_at = config
            .lock_pin
            .as_ref()
            .map(|p| papeo_core::pin_wait_secs(p.failures))
            .filter(|&s| s > 0)
            .map(|s| Instant::now() + std::time::Duration::from_secs(s));
        Self {
            config,
            active: None,
            split: None,
            detached: HashSet::new(),
            detached_focus: None,
            detached_hidden: false,
            area: Area::default(),
            overlay: false,
            window_focused: true,
            autostart: false,
            last_used: HashMap::new(),
            sleeping_mail: HashSet::new(),
            unread: HashMap::new(),
            page_unread: HashSet::new(),
            last_notified: HashMap::new(),
            last_notification: None,
            health: HashMap::new(),
            last_reload: HashMap::new(),
            downloads: VecDeque::new(),
            next_download_id: 1,
            recent: VecDeque::new(),
            silence: Default::default(),
            silence_active: false,
            silence_summary: None,
            pending_chat: HashMap::new(),
            // Bloqueia sempre ao abrir; sem PIN e sem autenticação do
            // sistema, `lock::check_availability` desfaz isso logo em seguida.
            locked: config_lock_enabled,
            system_auth: cfg!(any(target_os = "macos", windows)),
            authenticating: false,
            pin_retry_at,
            unfocused_since: None,
            update: UpdateStatus::Idle,
            update_checked: None,
            update_holds: HashSet::new(),
            update_auto_failed: None,
            update_auto_tried: None,
            update_auto_net_fails: 0,
            organizer: Organizer::default(),
            current_chat: HashMap::new(),
            organizer_error: None,
            mode_override: None,
            mail: HashMap::new(),
            mail_access: Default::default(),
            mail_windows: Default::default(),
            talk: HashMap::new(),
            wa: HashMap::new(),
            site_view: HashSet::new(),
            mail_setup: HashSet::new(),
        }
    }

    /// O IMAP está conectado: contador e avisos vêm dele, não do site.
    pub fn mail_live(&self, id: &str) -> bool {
        self.mail
            .get(id)
            .is_some_and(|m| m.status == MailStatus::Ok)
    }

    /// Como o app confirma a identidade: o PIN do Papeo, se definido; senão,
    /// a autenticação do sistema.
    pub fn lock_method(&self) -> LockMethod {
        if self.config.lock_pin.is_some() {
            LockMethod::Pin
        } else if self.system_auth {
            LockMethod::System
        } else {
            LockMethod::None
        }
    }

    pub fn service(&self, id: &str) -> Result<&Service, String> {
        self.config
            .services
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| tr("Serviço não encontrado.").to_owned())
    }

    pub fn service_mut(&mut self, id: &str) -> Result<&mut Service, String> {
        self.config
            .services
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| tr("Serviço não encontrado.").to_owned())
    }

    /// Acrescenta uma mensagem à conversa (que sobe para o topo).
    pub fn push_recent(&mut self, service_id: &str, title: &str, message: ChatMessage) {
        self.push_recent_keyed(service_id, title, None, message);
    }

    /// Como `push_recent`, com a chave da conversa (`talk:<token>`): casa
    /// pela chave, não pelo nome, e o nome acompanha o mais novo.
    pub fn push_recent_keyed(
        &mut self,
        service_id: &str,
        title: &str,
        key: Option<&str>,
        message: ChatMessage,
    ) {
        let pos = self.recent.iter().position(|c| {
            c.service_id == service_id
                && match key {
                    Some(key) => c.key.as_deref() == Some(key),
                    None => c.key.is_none() && c.title == title,
                }
        });
        let mut chat = match pos.and_then(|i| self.recent.remove(i)) {
            Some(mut chat) => {
                chat.title = title.to_owned();
                chat
            }
            None => RecentChat {
                service_id: service_id.to_owned(),
                title: title.to_owned(),
                key: key.map(str::to_owned),
                messages: VecDeque::new(),
                read_at: 0,
            },
        };
        // Respondeu: viu a conversa.
        if message.mine {
            chat.read_at = chat.read_at.max(message.at);
        }
        chat.messages.push_back(message);
        while chat.messages.len() > MAX_MESSAGES {
            chat.messages.pop_front();
        }
        self.recent.push_front(chat);
        self.recent.truncate(MAX_RECENT);
    }

    /// Marca como vista a conversa de chave `key` (`talk:<token>`).
    pub fn mark_read_key(&mut self, service_id: &str, key: &str) {
        let now = now_secs();
        for c in self.recent.iter_mut() {
            if c.service_id == service_id && c.key.as_deref() == Some(key) {
                c.read_at = now;
            }
        }
    }

    /// Chave da conversa recente (`talk:<token>`) que tem este nome, se só
    /// uma tem (spec 43, R3: nome repetido não decide sozinho).
    pub fn recent_key(&self, service_id: &str, title: &str) -> Option<String> {
        let mut keys = self
            .recent
            .iter()
            .filter(|c| c.service_id == service_id && c.title == title)
            .filter_map(|c| c.key.clone());
        let first = keys.next()?;
        keys.next().is_none().then_some(first)
    }

    /// Nome da conversa recente de chave `key`.
    pub fn recent_title(&self, service_id: &str, key: &str) -> Option<String> {
        self.recent
            .iter()
            .find(|c| c.service_id == service_id && c.key.as_deref() == Some(key))
            .map(|c| c.title.clone())
    }

    /// A conversa de chave `key` está nas recentes desta conta (o token
    /// usado para responder vem daqui, nunca de um site).
    pub fn has_recent_key(&self, service_id: &str, key: &str) -> bool {
        self.recent
            .iter()
            .any(|c| c.service_id == service_id && c.key.as_deref() == Some(key))
    }

    /// Marca a conversa como vista agora.
    pub fn mark_read(&mut self, service_id: &str, chat: &str) {
        let chat = papeo_core::clean_chat(chat);
        let now = now_secs();
        for c in self.recent.iter_mut() {
            if c.service_id == service_id && papeo_core::clean_chat(&c.title) == chat {
                c.read_at = now;
            }
        }
    }

    /// Lista de conversas do próprio site: a que aparece sem contador de não
    /// lidas foi lida lá (ou no celular). Mensagens dos últimos segundos
    /// esperam a próxima leitura (o contador do site pode ainda não ter
    /// aparecido). Devolve se alguma conversa deixou de ser não lida.
    pub fn apply_chat_list(&mut self, service_id: &str, list: &[(String, u32)]) -> bool {
        let read: Vec<String> = list
            .iter()
            .filter(|(_, unread)| *unread == 0)
            .map(|(title, _)| papeo_core::clean_chat(title))
            .collect();
        if read.is_empty() {
            return false;
        }
        let until = now_secs().saturating_sub(LIST_GRACE_SECS);
        let mut changed = false;
        for c in self
            .recent
            .iter_mut()
            .filter(|c| c.service_id == service_id)
        {
            if c.read_at < until && read.contains(&papeo_core::clean_chat(&c.title)) {
                let before = c.has_unread();
                c.read_at = until;
                changed |= before != c.has_unread();
            }
        }
        changed
    }

    /// A conversa aberta na conta à vista, com a janela em foco, conta como
    /// vista. Chamado a cada estado publicado.
    pub fn mark_seen(&mut self) {
        if self.locked {
            return;
        }
        let mut shown: Vec<String> = Vec::new();
        if self.window_focused && !self.overlay {
            shown.extend(self.active.iter().cloned());
            if let Some(split) = &self.split {
                shown.extend(
                    split
                        .panes
                        .iter()
                        .filter(|id| self.shown_in_main(id))
                        .cloned(),
                );
            }
        }
        shown.extend(self.detached_focus.iter().cloned());
        shown.sort();
        shown.dedup();
        for id in shown {
            if let Some(chat) = self.current_chat.get(&id).cloned() {
                self.mark_read(&id, &chat);
            }
        }
    }

    /// Esquece as mensagens de um serviço (removido ou "sair da conta").
    pub fn forget_recent(&mut self, service_id: &str) {
        self.recent.retain(|m| m.service_id != service_id);
        self.silence.forget(service_id);
        self.silence_summary = self
            .silence_summary
            .take()
            .and_then(|s| s.without(service_id));
        self.pending_chat.remove(service_id);
        self.current_chat.remove(service_id);
    }

    fn recent_views(&self) -> Vec<RecentView> {
        let preview = self.config.settings.notification_preview;
        self.recent
            .iter()
            .filter_map(|chat| {
                let service = self.service(&chat.service_id).ok()?;
                let last = chat.messages.back()?;
                let last_in = chat.messages.iter().rev().find(|m| !m.mine).unwrap_or(last);
                let (title, body) =
                    papeo_core::recent_text(preview, self.locked, &chat.title, &last_in.body)?;
                let full = preview == papeo_core::NotificationPreview::Full;
                let messages = if full {
                    chat.messages
                        .iter()
                        .map(|m| MessageView {
                            body: papeo_core::clip(&m.body, 240),
                            at: m.at,
                            mine: m.mine,
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                Some(RecentView {
                    service_id: chat.service_id.clone(),
                    title,
                    chat: chat.title.clone(),
                    body: if last_in.mine { String::new() } else { body },
                    at: last.at,
                    messages,
                    can_reply: self.can_reply(&service.id),
                    open: chat.key.clone(),
                    unread: chat.has_unread(),
                })
            })
            .collect()
    }

    /// Põe `id` na tela dividida (spec 44, R2–R5): sem divisão, ao lado
    /// da conta em foco; com 2 painéis, acrescenta o terceiro na orientação
    /// atual; `pane` troca a conta daquele painel (ou a posição, se `id` já
    /// está na divisão). Nunca uma conta repetida, separada ou um quarto
    /// painel. `ratios`: as proporções guardadas para a nova combinação.
    pub fn split_place(
        &mut self,
        id: &str,
        side: SplitSide,
        ratios: Option<&[f64]>,
        pane: Option<usize>,
    ) -> Result<(), String> {
        self.service(id)?;
        if self.detached.contains(id) {
            return Err(
                tr("Volte a conta para a janela principal antes de dividir a tela.").into(),
            );
        }
        let other = self
            .active
            .clone()
            .filter(|a| a != id && !self.detached.contains(a));
        let Some(split) = self.split.as_mut() else {
            let other = other.ok_or(tr("Abra outra conta antes de dividir a tela."))?;
            let panes = if side.front() {
                vec![id.to_owned(), other]
            } else {
                vec![other, id.to_owned()]
            };
            self.split = Some(Split::new(side.dir(), panes, ratios.unwrap_or(&[])));
            return Ok(());
        };
        let n = split.panes.len();
        match (split.index(id), pane.filter(|&p| p < n)) {
            // Solta sobre outro painel: troca de lugar com ele.
            (Some(from), Some(to)) => split.panes.swap(from, to),
            // Conta de fora sobre um painel: ocupa o lugar dele.
            (None, Some(to)) => split.panes[to] = id.to_owned(),
            // Já na divisão: só muda de posição. Com 2 painéis, o lado da
            // outra orientação troca também a orientação (R4).
            (Some(from), None) => {
                let moved = split.panes.remove(from);
                if side.front() {
                    split.panes.insert(0, moved);
                } else {
                    split.panes.push(moved);
                }
                if n == 2 && split.dir != side.dir() {
                    split.dir = side.dir();
                    split.ratios = Split::fit_ratios(ratios.unwrap_or(&split.ratios), n);
                }
            }
            (None, None) => {
                if n >= SPLIT_MAX_PANES {
                    return Err(tr("A tela já está dividida em três.").into());
                }
                if side.front() {
                    split.panes.insert(0, id.to_owned());
                } else {
                    split.panes.push(id.to_owned());
                }
                split.ratios = Split::fit_ratios(ratios.unwrap_or(&[]), n + 1);
            }
        }
        Ok(())
    }

    /// Resposta rápida oferecida para a conta: mensageiro conhecido e
    /// nenhum ponto de apoio dela sumido do site há tempo demais (spec 14);
    /// no Talk (spec 43, R6 e R8), conectado ao leitor com o vigia em dia
    /// (senha recusada, sem senha ou servidor fora escondem "Responder").
    pub fn can_reply(&self, id: &str) -> bool {
        let Ok(service) = self.service(id) else {
            return false;
        };
        // WhatsApp no leitor (spec 52, R15): pela conexão nativa, conectada.
        if service.wa_reader() {
            return self.wa.get(id).is_some_and(|w| w.status == MailStatus::Ok);
        }
        if service.kind.replies_by_api() {
            return service.talk_reader()
                && self
                    .talk
                    .get(id)
                    .is_some_and(|t| t.status == MailStatus::Ok);
        }
        service.kind.supports_chat() && self.health.get(id).is_none_or(|h| h.probes.can_reply())
    }

    pub fn push_download(&mut self, mut entry: DownloadEntry) -> u64 {
        entry.id = self.next_download_id;
        self.next_download_id += 1;
        self.downloads.push_front(entry);
        self.downloads.truncate(MAX_DOWNLOADS);
        self.next_download_id - 1
    }
}

/// Configuração desta sessão quando `services.json` existe mas está preso
/// por outro programa (ver `papeo_core::load_guarded`).
pub const FALLBACK_STORE: &str = "services.sessao.json";

pub struct AppState {
    pub store_path: PathBuf,
    pub organizer_path: PathBuf,
    pub sessions_dir: PathBuf,
    pub inner: Mutex<Inner>,
    pub config_disk: DiskWriter,
    pub organizer_disk: DiskWriter,
}

/// Grava um arquivo fora do `AppState::lock()` sem trocar a ordem: cada
/// versão recebe um número sob o lock, e uma versão mais velha que a já
/// gravada é descartada (a nova já contém a alteração dela).
#[derive(Default)]
pub struct DiskWriter {
    next: AtomicU64,
    written: Mutex<u64>,
}

/// Arquivo pronto para gravar, preparado sob o lock.
#[must_use = "grave com AppState::write depois de soltar o lock"]
pub struct Staged {
    organizer: bool,
    ticket: u64,
    body: Vec<u8>,
}

impl AppState {
    /// Sessão com a configuração provisória: as contas reais estão em
    /// `services.json`, que não pôde ser lido.
    pub fn config_fallback(&self) -> bool {
        self.store_path
            .file_name()
            .is_some_and(|n| n == FALLBACK_STORE)
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Prepara `config.json`. Chamar com o lock (recebe `&Inner` dele).
    pub fn stage(&self, inner: &Inner) -> Result<Staged, String> {
        Ok(Staged {
            organizer: false,
            ticket: self.config_disk.next.fetch_add(1, Ordering::SeqCst) + 1,
            body: papeo_core::encode_config(&inner.config)?,
        })
    }

    /// Prepara `organizer.json`. Chamar com o lock (recebe `&Inner` dele).
    pub fn stage_organizer(&self, inner: &Inner) -> Result<Staged, String> {
        if let Some(err) = &inner.organizer_error {
            return Err(err.clone());
        }
        Ok(Staged {
            organizer: true,
            ticket: self.organizer_disk.next.fetch_add(1, Ordering::SeqCst) + 1,
            body: papeo_core::encode_organizer(&inner.organizer)?,
        })
    }

    /// Grava o que foi preparado, já sem o `AppState::lock()`.
    pub fn write(&self, staged: Staged) -> Result<(), String> {
        let (disk, path) = if staged.organizer {
            (&self.organizer_disk, &self.organizer_path)
        } else {
            (&self.config_disk, &self.store_path)
        };
        let mut written = disk.written.lock().unwrap_or_else(|e| e.into_inner());
        if staged.ticket <= *written {
            return Ok(());
        }
        papeo_core::write_atomic(path, &staged.body)?;
        *written = staged.ticket;
        Ok(())
    }

    /// Grava `config.json` na hora. Só na inicialização, antes de qualquer
    /// outra thread usar o estado.
    pub fn persist(&self, inner: &Inner) -> Result<(), String> {
        self.write(self.stage(inner)?)
    }

    /// Altera a configuração e grava em seguida (fora do lock).
    pub fn update<T>(&self, f: impl FnOnce(&mut Inner) -> Result<T, String>) -> Result<T, String> {
        let (out, staged) = {
            let mut inner = self.lock();
            let out = f(&mut inner);
            inner.refresh_mail_access();
            let out = out?;
            let staged = self.stage(&inner)?;
            (out, staged)
        };
        self.write(staged)?;
        Ok(out)
    }
}

/// Chave de conversa que só a própria conexão do serviço conhece (Talk pela
/// API, WhatsApp no leitor): `talk:<token>` ou `wa:<jid>`.
pub fn is_api_key(key: &str) -> bool {
    key.starts_with(crate::talk::OPEN_PREFIX) || key.starts_with(crate::whatsapp::OPEN_PREFIX)
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Dia da semana (0 = domingo … 6 = sábado) e minuto do dia locais, do
/// mesmo instante (sem parear segunda com 00:00 de terça na virada).
pub fn local_clock() -> (u8, u16) {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now();
    (
        now.weekday().num_days_from_sunday() as u8,
        (now.hour() * 60 + now.minute()) as u16,
    )
}

impl Inner {
    /// Modo valendo agora (trabalho, pessoal ou todas as contas).
    pub fn current_mode(&self) -> Mode {
        let (weekday, minute) = local_clock();
        self.config
            .settings
            .current_mode(weekday, minute, now_secs(), self.mode_override)
    }

    /// A troca manual do automático ainda vale.
    pub fn mode_manual(&self) -> bool {
        self.config.settings.mode == ModeChoice::Auto
            && self.mode_override.is_some_and(|o| o.holds(now_secs()))
    }
}

/// Troca o modo. No automático, vale até o expediente mudar (voltar ao
/// modo do horário desfaz a troca); fora dele, vira a escolha gravada.
pub fn choose_mode(inner: &mut Inner, mode: Mode) {
    let s = &inner.config.settings;
    if s.mode == ModeChoice::Auto {
        let (weekday, minute) = local_clock();
        let scheduled = s.mode.scheduled(&s.work_hours, weekday, minute);
        let now = now_secs();
        let until = s
            .mode
            .minutes_until_change(&s.work_hours, weekday, minute)
            .map_or(u64::MAX, |m| now - now % 60 + u64::from(m) * 60);
        inner.mode_override = (mode != scheduled).then_some(ModeOverride { mode, until });
    } else {
        inner.config.settings.mode = match mode {
            Mode::All => ModeChoice::All,
            Mode::Work => ModeChoice::Work,
            Mode::Personal => ModeChoice::Personal,
        };
        inner.mode_override = None;
    }
}

/// Minutos desde a meia-noite, na hora local.
pub fn local_minute_of_day() -> u16 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

/// Situação da atualização do app, mostrada na interface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        notes: Option<String>,
        /// As mesmas notas em inglês (`notesEn` do `latest.json`, spec 20).
        #[serde(rename = "notesEn")]
        notes_en: Option<String>,
        /// Quando este Papeo viu a versão disponível pela primeira vez, em
        /// segundos Unix (arquivo `update-seen`): a instalação sozinha
        /// espera um dia a partir daqui (spec 10, R10).
        seen: Option<u64>,
        /// Por que a última instalação sozinha falhou (R14).
        #[serde(rename = "autoError")]
        auto_error: Option<String>,
    },
    /// Baixando e instalando; `percent` sem valor se o tamanho é desconhecido.
    Installing {
        percent: Option<u8>,
    },
    Failed {
        message: String,
    },
}

impl UpdateStatus {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Installing { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceStatus {
    Ok,
    Sleeping,
    LoggedOut,
    Unresponsive,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ServiceView {
    #[serde(flatten)]
    pub service: Service,
    pub loaded: bool,
    pub unread: u32,
    pub status: ServiceStatus,
    /// Minutos desde o último uso (None = não usado nesta sessão).
    pub idle_minutes: Option<u64>,
    /// Conversa aberta no site (sem valor com o app bloqueado).
    pub chat: Option<String>,
    /// A conta faz parte do modo atual (trabalho/pessoal).
    pub in_mode: bool,
    /// Avisos por IMAP (só contas que os usam).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mail_status: Option<MailStatus>,
    /// Não é persistida. Um novo login invalida salas e ações já abertas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk_generation: Option<u64>,
    /// Tem assinatura formatada (spec 22); o HTML dela fica fora do estado
    /// publicado (`mail_signature`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub signature_rich: bool,
    /// Abre no leitor de e-mail do Papeo (o site só quando pedido).
    pub reader: bool,
    /// WhatsApp no leitor do Papeo (spec 52), mesmo com o site aberto por
    /// cima agora.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub whatsapp_reader: bool,
    /// Aberta numa janela separada (spec 32).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// Servidor de envio (SMTP) da conta, `host:porta`, para mostrar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mail_smtp: Option<String>,
    /// Pontos de apoio do site relatados pela página (spec 14).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<papeo_core::probes::ProbeView>,
}

/// Como o bloqueio confirma a identidade.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum LockMethod {
    None,
    System,
    Pin,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub services: Vec<ServiceView>,
    pub active: Option<String>,
    pub split: Option<SplitView>,
    pub total_unread: u32,
    pub settings: Settings,
    pub dnd_active: bool,
    pub autostart: bool,
    pub downloads: Vec<DownloadEntry>,
    pub downloads_dir: String,
    pub locked: bool,
    /// Há como desbloquear (PIN do Papeo ou autenticação do sistema).
    pub lock_available: bool,
    pub lock_method: LockMethod,
    /// O sistema oferece Touch ID/senha ou Windows Hello.
    pub system_auth: bool,
    pub update: UpdateStatus,
    pub app_version: String,
    /// A configuração não pôde ser gravada no lugar (arquivo preso ou com
    /// contas de uma versão mais nova): as mudanças desta sessão não ficam.
    pub config_provisional: bool,
    /// Mensagens recentes, mais nova primeiro (vazia com o app bloqueado).
    pub recent: Vec<RecentView>,
    /// Tarefas atrasadas e para hoje (zero com o app bloqueado).
    pub tasks: crate::organizer::TaskCounts,
    /// Resumo do último silêncio (spec 17); vazio com o app bloqueado, sem
    /// conversas com a prévia oculta.
    pub silence_summary: Option<papeo_core::SilenceSummary>,
    /// Modo valendo agora.
    pub mode: Mode,
    /// O modo foi trocado à mão no automático (até o expediente mudar).
    pub mode_manual: bool,
    /// Versão do estado: sobe a cada mudança enviada. A interface ignora um
    /// estado mais velho que chegue depois (resposta de comando atrasada).
    pub rev: u64,
    /// Idioma efetivo (spec 20).
    pub lang: papeo_core::Lang,
}

/// Versão do último estado enviado (ver `Snapshot::rev`).
static REV: AtomicU64 = AtomicU64::new(1);

pub fn status_of(inner: &Inner, id: &str, loaded: bool) -> ServiceStatus {
    if !loaded {
        return ServiceStatus::Sleeping;
    }
    let Some(health) = inner.health.get(id) else {
        return ServiceStatus::Ok;
    };
    if health.logged_out {
        return ServiceStatus::LoggedOut;
    }
    // Só o serviço visível, com a janela em foco, é julgado: os ocultos têm
    // timers desacelerados pelo sistema e dariam falso alarme.
    let visible = !inner.locked
        && ((inner.shown_in_main(id) && inner.window_focused && !inner.overlay)
            || inner.detached_focus.as_deref() == Some(id));
    let since = health.last_beat.unwrap_or(health.created);
    if visible
        && health.created.elapsed() > UNRESPONSIVE_AFTER
        && since.elapsed() > UNRESPONSIVE_AFTER
    {
        return ServiceStatus::Unresponsive;
    }
    ServiceStatus::Ok
}

pub fn snapshot(app: &AppHandle) -> Snapshot {
    let state = app.state::<AppState>();
    let downloads_dir = crate::downloads::downloads_dir(app);
    let mut inner = state.lock();
    inner.mark_seen();
    inner.refresh_mail_access();
    let mode = inner.current_mode();
    let services = inner
        .config
        .services
        .iter()
        .map(|s| {
            let loaded = app.get_webview(&s.id).is_some();
            // A assinatura formatada (imagens) fica fora do estado publicado.
            let mut service = s.clone();
            let signature_rich = match service.mail.as_mut() {
                Some(m) => !std::mem::take(&mut m.signature_html).is_empty(),
                None => false,
            };
            ServiceView {
                talk_generation: inner.talk.get(&s.id).map(|live| live.generation),
                service,
                signature_rich,
                loaded,
                // Com o IMAP conectado, vale o número do servidor (o site
                // pode estar hibernado).
                unread: match inner
                    .mail
                    .get(&s.id)
                    .or_else(|| inner.talk.get(&s.id))
                    .or_else(|| inner.wa.get(&s.id).filter(|_| s.wa_reader()))
                {
                    Some(m) if m.status == MailStatus::Ok => m.unread,
                    // Site hibernado e IMAP reconectando: o último número dele.
                    Some(m)
                        if !loaded
                            && !matches!(m.status, MailStatus::Auth | MailStatus::NoPassword) =>
                    {
                        m.unread
                    }
                    _ => inner.unread.get(&s.id).copied().unwrap_or(0),
                },
                status: status_of(&inner, &s.id, loaded),
                idle_minutes: if inner.on_screen(&s.id) {
                    Some(0)
                } else {
                    inner
                        .last_used
                        .get(&s.id)
                        .map(|t| t.elapsed().as_secs() / 60)
                },
                // O leitor do WhatsApp informa a conversa aberta sem o site
                // (painel do contato, spec 52 R36).
                chat: if inner.locked || !(loaded || s.wa_reader()) {
                    None
                } else {
                    inner.current_chat.get(&s.id).cloned()
                },
                in_mode: mode.allows(s.context),
                mail_status: if s.mail.is_some() {
                    Some(
                        inner
                            .mail
                            .get(&s.id)
                            .map_or(MailStatus::Connecting, |m| m.status.clone()),
                    )
                } else if s.talk_reader() {
                    Some(
                        inner
                            .talk
                            .get(&s.id)
                            .map_or(MailStatus::Connecting, |m| m.status.clone()),
                    )
                } else if s.wa_reader() {
                    Some(
                        inner
                            .wa
                            .get(&s.id)
                            .map_or(MailStatus::Connecting, |m| m.status.clone()),
                    )
                } else {
                    None
                },
                reader: inner.reader(&s.id),
                whatsapp_reader: s.wa_reader(),
                detached: inner.detached.contains(&s.id),
                mail_smtp: s.mail.as_ref().map(|m| {
                    let smtp = m.smtp();
                    format!("{}:{}", smtp.host, smtp.port)
                }),
                probes: inner
                    .health
                    .get(&s.id)
                    .filter(|_| loaded)
                    .map(|h| h.probes.view())
                    .unwrap_or_default(),
            }
        })
        .collect::<Vec<_>>();
    // Contas fora do modo não contam (nem no ícone do Dock/bandeja).
    let total_unread = services
        .iter()
        .filter(|s| s.in_mode)
        .map(|s| s.unread)
        .sum();
    let hidden: HashSet<&str> = services
        .iter()
        .filter(|s| !s.in_mode)
        .map(|s| s.service.id.as_str())
        .collect();
    let mut recent = inner.recent_views();
    recent.retain(|r| !hidden.contains(r.service_id.as_str()));
    Snapshot {
        services,
        active: inner.active.clone(),
        split: inner.split.as_ref().map(|s| s.view(inner.area)),
        total_unread,
        dnd_active: inner
            .config
            .settings
            .dnd_active(now_secs(), local_minute_of_day()),
        settings: inner.config.settings.clone(),
        autostart: inner.autostart,
        downloads: inner.downloads.iter().cloned().collect(),
        downloads_dir: downloads_dir.to_string_lossy().into_owned(),
        locked: inner.locked,
        lock_available: inner.lock_method() != LockMethod::None,
        lock_method: inner.lock_method(),
        system_auth: inner.system_auth,
        update: inner.update.clone(),
        app_version: app.package_info().version.to_string(),
        config_provisional: state.config_fallback(),
        recent,
        silence_summary: silence_view(&inner, mode),
        tasks: crate::organizer::counts(&inner),
        mode,
        mode_manual: inner.mode_manual(),
        lang: papeo_core::i18n::lang(),
        rev: REV.load(Ordering::SeqCst),
    }
}

/// Resumo do silêncio como a interface pode ver (spec 17): nada bloqueado;
/// sem contas fora do modo atual (como as recentes); sem conversas com a
/// prévia oculta.
fn silence_view(inner: &Inner, mode: Mode) -> Option<papeo_core::SilenceSummary> {
    if inner.locked {
        return None;
    }
    let mut summary = inner.silence_summary.clone()?;
    let hidden: Vec<String> = summary
        .accounts
        .iter()
        .filter(|a| {
            inner
                .service(&a.service_id)
                .map_or(true, |svc| !mode.allows(svc.context))
        })
        .map(|a| a.service_id.clone())
        .collect();
    for id in hidden {
        summary = summary.without(&id)?;
    }
    if inner.config.settings.notification_preview == papeo_core::NotificationPreview::Hidden {
        summary = summary.without_chats();
    }
    Some(summary)
}

/// Comparar na forma serializada evita duplicar todos os tipos do estado.
/// Publicar o estado completo ao travar/destravar também elimina referências
/// a conteúdo do estado anterior em todas as janelas locais.
fn state_event<'a>(previous: &str, body: &'a str, rev: u64) -> std::borrow::Cow<'a, str> {
    use serde_json::value::RawValue;
    use std::borrow::Cow;
    use std::collections::BTreeMap;
    type Fields<'a> = BTreeMap<&'a str, &'a RawValue>;
    if previous.is_empty() || rev < 2 {
        return Cow::Borrowed(body);
    }
    let (Ok(old), Ok(mut fields)) = (
        serde_json::from_str::<Fields>(previous),
        serde_json::from_str::<Fields>(body),
    ) else {
        return Cow::Borrowed(body);
    };
    if old.get("locked").is_none_or(|v| v.get() != "false")
        || fields.get("locked").is_none_or(|v| v.get() != "false")
        || old.get("rev").and_then(|v| v.get().parse::<u64>().ok()) != Some(rev - 1)
        || old.keys().any(|k| !fields.contains_key(k))
    {
        return Cow::Borrowed(body);
    }
    fields.retain(|k, v| *k != "rev" && old.get(k).is_none_or(|prior| prior.get() != v.get()));
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Delta<'a> {
        base_rev: u64,
        rev: u64,
        changes: Fields<'a>,
    }
    match serde_json::to_string(&Delta {
        base_rev: rev - 1,
        rev,
        changes: fields,
    }) {
        Ok(delta) if delta.len() < body.len() => Cow::Owned(delta),
        _ => Cow::Borrowed(body),
    }
}

/// Envia o estado à interface e atualiza badge e bandeja.
/// Só envia se o estado mudou desde o último envio: a interface não refaz a
/// tela à toa (muitos avisos do site não mudam nada visível). Convertido
/// uma vez só para a janela principal e a mini janela.
pub fn publish(app: &AppHandle) -> Snapshot {
    // Último estado enviado (com a versão de então). Montar, comparar e
    // enviar sob o mesmo lock: dois envios simultâneos não chegam trocados.
    // Ordem: este lock e depois o do estado; quem segura o do estado nunca
    // chama `publish`.
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let mut snap = snapshot(app);
    // Ordem dos estados para a bandeja (tirada sob o mesmo lock).
    static TRAY_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TRAY_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let body = serde_json::to_string(&snap).unwrap_or_default();
    let mut views = Vec::new();
    if body != *last {
        snap.rev = REV.fetch_add(1, Ordering::SeqCst) + 1;
        let next = serde_json::to_string(&snap).unwrap_or_default();
        let message = state_event(&last, &next, snap.rev);
        if let Ok(raw) = serde_json::from_str::<&serde_json::value::RawValue>(&message) {
            let _ = app.emit_to(UI_WEBVIEW, STATE_EVENT, raw);
            // Leitores em janela separada (spec 32).
            for s in snap.services.iter().filter(|s| s.detached && s.reader) {
                let label = format!("{}{}", crate::detach::READER_PREFIX, s.service.id);
                let _ = app.emit_to(label.as_str(), STATE_EVENT, raw);
            }
            // Abertas fora da janela principal, a mensagem e a composição
            // também precisam das pausas de modo, de leitor e de bloqueio.
            views = crate::mail_view::labels();
            for label in views.iter().chain(crate::compose_window::labels().iter()) {
                let _ = app.emit_to(label.as_str(), STATE_EVENT, raw);
            }
            // Fechada, a mini janela recebe o estado atual ao abrir.
            if crate::popover::is_shown() {
                let _ = app.emit_to(crate::popover::POPOVER, STATE_EVENT, raw);
            }
        }
        *last = next;
    }
    drop(last);
    if !views.is_empty() {
        crate::mail_view::sync_access(app);
    }
    crate::tray::refresh(app, &snap, seq);
    snap
}

#[cfg(test)]
mod tests {
    use super::*;
    use papeo_core::{Service, ServiceKind};

    fn area(width: f64, height: f64) -> Area {
        Area {
            x: 100.0,
            y: 50.0,
            width,
            height,
        }
    }

    fn split(dir: SplitDir, ids: &[&str], ratios: &[f64]) -> Split {
        Split::new(dir, ids.iter().map(|s| s.to_string()).collect(), ratios)
    }

    #[test]
    fn split_panes_divide_the_area() {
        // Duas colunas: os mesmos retângulos da spec 30 (R18).
        let area = area(1006.0, 700.0);
        let s = split(SplitDir::Columns, &["a", "b"], &[0.5]);
        let r = s.rects(area);
        assert_eq!(
            (r[0].x, r[0].width, r[0].y, r[0].height),
            (100.0, 500.0, 53.0, 697.0)
        );
        assert_eq!((r[1].x, r[1].width), (606.0, 500.0));
        assert_eq!(r[0].width + SPLIT_GAP + r[1].width, area.width);
        // Proporções inválidas valem a divisão igual (R19); o mínimo é 20%.
        assert_eq!(Split::fit_ratios(&[f64::NAN], 2), vec![0.5]);
        assert_eq!(Split::fit_ratios(&[0.9, 0.1], 2), vec![0.5]);
        assert_eq!(Split::fit_ratios(&[0.95], 2), vec![0.8]);
        assert_eq!(Split::fit_ratios(&[0.1, 0.15], 3), vec![0.2, 0.4]);
    }

    #[test]
    fn split_in_rows_and_three_panes() {
        // Duas linhas: a faixa de foco no alto de cada uma.
        let a = area(800.0, 606.0);
        let r = split(SplitDir::Rows, &["a", "b"], &[0.5]).rects(a);
        assert_eq!(
            (r[0].x, r[0].y, r[0].width, r[0].height),
            (100.0, 53.0, 800.0, 297.0)
        );
        assert_eq!((r[1].y, r[1].height), (359.0, 297.0));
        // Três colunas iguais: 2 divisores de 6 px.
        let wide = area(1212.0, 700.0);
        let r = split(SplitDir::Columns, &["a", "b", "c"], &[]).rects(wide);
        let xs: Vec<(f64, f64)> = r.iter().map(|p| (p.x - 100.0, p.width)).collect();
        assert_eq!(xs, vec![(0.0, 400.0), (406.0, 400.0), (812.0, 400.0)]);
        // Três linhas.
        let tall = area(800.0, 900.0);
        let r = split(SplitDir::Rows, &["a", "b", "c"], &[0.3, 0.6]).rects(tall);
        let total: f64 = r.iter().map(|p| p.height + SPLIT_BAR).sum::<f64>() + 2.0 * SPLIT_GAP;
        assert_eq!(total, 900.0);
    }

    #[test]
    fn split_minimum_and_collapsed() {
        // Mínimo em pixels (R6): 320 px por coluna, mesmo com 20%.
        let a = area(1006.0, 700.0);
        let s = split(SplitDir::Columns, &["a", "b"], &[0.2]);
        assert!(s.rects(a)[0].width >= 320.0);
        // Janela mínima (R13): ~700×540 comporta 2 colunas e 2 linhas…
        let min = area(700.0, 540.0);
        assert!(!split(SplitDir::Columns, &["a", "b"], &[]).collapsed(min));
        assert!(!split(SplitDir::Rows, &["a", "b"], &[]).collapsed(min));
        // …mas nenhuma divisão em 3 (R12).
        assert!(split(SplitDir::Columns, &["a", "b", "c"], &[]).collapsed(min));
        assert!(split(SplitDir::Rows, &["a", "b", "c"], &[]).collapsed(min));
        assert!(!split(SplitDir::Columns, &["a", "b", "c"], &[]).collapsed(area(1000.0, 540.0)));
        assert!(
            split(SplitDir::Rows, &["a", "b"], &[])
                .view(area(700.0, 480.0))
                .collapsed
        );
    }

    fn inner_with(n: usize) -> (Inner, Vec<String>) {
        let services: Vec<Service> = (0..n)
            .map(|_| Service::new(ServiceKind::Whatsapp, None, None).unwrap())
            .collect();
        let ids = services.iter().map(|s| s.id.clone()).collect();
        let config = Config {
            services,
            ..Config::default()
        };
        (Inner::new(config), ids)
    }

    #[test]
    fn leaving_a_pane_keeps_the_others() {
        let (mut inner, ids) = inner_with(3);
        inner.locked = false;
        inner.area = area(1212.0, 700.0);
        inner.split = Some(Split::new(SplitDir::Columns, ids.clone(), &[0.2, 0.6]));
        inner.active = Some(ids[1].clone());
        assert!(ids
            .iter()
            .all(|id| inner.on_screen(id) && inner.in_main(id)));
        assert!(ids.iter().all(|id| inner.pane_area(id).is_some()));
        // Sai o painel em foco (3 → 2): o vizinho fica em foco e as
        // proporções se renormalizam (20% e 40% → 1/3 e 2/3).
        inner.leave_split(&ids[1]);
        let s = inner.split.clone().unwrap();
        assert_eq!(s.panes, vec![ids[0].clone(), ids[2].clone()]);
        assert!((s.ratios[0] - 0.2 / 0.6).abs() < 1e-9);
        assert_eq!(inner.active.as_deref(), Some(ids[2].as_str()));
        assert!(!inner.on_screen(&ids[1]));
        // Sai outro (2 → 1): a divisão fecha e a outra conta fica em foco.
        inner.leave_split(&ids[2]);
        assert!(inner.split.is_none());
        assert_eq!(inner.active.as_deref(), Some(ids[0].as_str()));
        // Conta fora da divisão: nada muda.
        inner.leave_split(&ids[1]);
        assert_eq!(inner.active.as_deref(), Some(ids[0].as_str()));
    }

    #[test]
    fn collapsed_split_shows_only_the_focused_pane() {
        let (mut inner, ids) = inner_with(3);
        inner.area = area(700.0, 540.0);
        inner.split = Some(Split::new(SplitDir::Columns, ids.clone(), &[]));
        inner.active = Some(ids[0].clone());
        // Recolhida: os de trás ficam ocultos, mas continuam na tela (R14).
        assert_eq!(inner.pane_area(&ids[0]).map(|a| a.width), Some(700.0));
        assert!(inner.pane_area(&ids[1]).is_none());
        assert!(inner.on_screen(&ids[1]) && inner.on_screen(&ids[2]));
        // Mas não contam como vistos: avisos e não lidas continuam.
        assert!(inner.shown_in_main(&ids[0]));
        assert!(!inner.shown_in_main(&ids[1]) && !inner.shown_in_main(&ids[2]));
    }

    #[test]
    fn split_place_validates_and_places() {
        let (mut inner, ids) = inner_with(4);
        let [a, b, c, d] = [&ids[0], &ids[1], &ids[2], &ids[3]];
        // Sem conta aberta: não divide.
        assert!(inner.split_place(a, SplitSide::Right, None, None).is_err());
        inner.active = Some(a.clone());
        // A mesma conta em foco não divide com ela mesma.
        assert!(inner.split_place(a, SplitSide::Right, None, None).is_err());
        // Conta separada não entra (R5).
        inner.detached.insert(d.clone());
        assert!(inner.split_place(d, SplitSide::Right, None, None).is_err());
        // Conta inexistente também não.
        assert!(inner
            .split_place("svc-nada", SplitSide::Right, None, None)
            .is_err());
        // Em cima: linhas, com a proporção guardada.
        inner
            .split_place(b, SplitSide::Top, Some(&[0.4]), None)
            .unwrap();
        let s = inner.split.clone().unwrap();
        assert_eq!(
            (s.dir, s.panes.clone()),
            (SplitDir::Rows, vec![b.clone(), a.clone()])
        );
        assert_eq!(s.ratios, vec![0.4]);
        // Terceiro painel na orientação atual, mesmo pedido de lado (R3).
        inner.split_place(c, SplitSide::Right, None, None).unwrap();
        let s = inner.split.clone().unwrap();
        assert_eq!(s.dir, SplitDir::Rows);
        assert_eq!(s.panes, vec![b.clone(), a.clone(), c.clone()]);
        assert_eq!(s.ratios.len(), 2);
        // Quarto painel: recusado; repetida só muda de lugar (R5).
        inner.detached.clear();
        assert!(inner.split_place(d, SplitSide::Bottom, None, None).is_err());
        inner.split_place(c, SplitSide::Top, None, None).unwrap();
        assert_eq!(
            inner.split.as_ref().unwrap().panes,
            vec![c.clone(), b.clone(), a.clone()]
        );
        // Sobre um painel (3 abertos): troca a conta dele, sem mudar o leiaute.
        inner
            .split_place(d, SplitSide::Left, None, Some(1))
            .unwrap();
        let s = inner.split.clone().unwrap();
        assert_eq!(s.panes, vec![c.clone(), d.clone(), a.clone()]);
        assert_eq!(s.dir, SplitDir::Rows);
        // Uma da divisão sobre outro painel: trocam de lugar.
        inner
            .split_place(a, SplitSide::Left, None, Some(0))
            .unwrap();
        assert_eq!(
            inner.split.as_ref().unwrap().panes,
            vec![a.clone(), d.clone(), c.clone()]
        );
        // Com 2 painéis, o lado da outra orientação troca a orientação (R4).
        inner.leave_split(c);
        inner.split_place(a, SplitSide::Right, None, None).unwrap();
        let s = inner.split.clone().unwrap();
        assert_eq!(
            (s.dir, s.panes),
            (SplitDir::Columns, vec![d.clone(), a.clone()])
        );
    }

    #[test]
    fn every_pane_marks_its_chat_seen() {
        let (mut inner, ids) = inner_with(3);
        inner.locked = false;
        let past = now_secs() - 60;
        for id in &ids {
            inner.push_recent(id, "Ana", incoming(past));
            inner.current_chat.insert(id.clone(), "Ana".into());
        }
        inner.split = Some(Split::new(SplitDir::Rows, ids.clone(), &[]));
        inner.active = Some(ids[0].clone());
        inner.window_focused = true;
        inner.mark_seen();
        assert_eq!(unread(&inner), [false, false, false]);
    }

    fn inner_with_service() -> (Inner, String) {
        let service = Service::new(ServiceKind::Whatsapp, None, None).unwrap();
        let id = service.id.clone();
        let config = Config {
            services: vec![service],
            ..Config::default()
        };
        (Inner::new(config), id)
    }

    fn unread(inner: &Inner) -> Vec<bool> {
        inner.recent_views().iter().map(|v| v.unread).collect()
    }

    fn incoming(at: u64) -> ChatMessage {
        ChatMessage {
            body: "Oi".into(),
            at,
            mine: false,
        }
    }

    #[test]
    fn chats_read_when_seen_or_answered() {
        let (mut inner, id) = inner_with_service();
        let past = now_secs() - 60;
        inner.push_recent(&id, "Ana", incoming(past));
        assert_eq!(unread(&inner), [true]);

        // Respondida pelo Papeo: lida.
        inner.push_recent(
            &id,
            "Ana",
            ChatMessage {
                body: "Já vou".into(),
                at: past + 1,
                mine: true,
            },
        );
        assert_eq!(unread(&inner), [false]);

        // Mensagem nova: não lida de novo.
        inner.push_recent(&id, "Ana", incoming(past + 2));
        assert_eq!(unread(&inner), [true]);

        // Aberta numa conta em segundo plano ou com a janela sem foco: não conta.
        inner.current_chat.insert(id.clone(), "Ana".into());
        inner.window_focused = false;
        inner.active = Some(id.clone());
        inner.mark_seen();
        assert_eq!(unread(&inner), [true]);

        // Aberta na conta à vista, com a janela em foco: lida.
        inner.window_focused = true;
        inner.mark_seen();
        assert_eq!(unread(&inner), [false]);
    }

    #[test]
    fn files_only_connection_keeps_the_talk_on_the_site() {
        // Spec 51, P2: conectada só para os arquivos, a conta continua no
        // site (sem leitor, sem "Responder" pela API).
        use papeo_core::talk::TalkAccount;
        let mut service =
            Service::new(ServiceKind::Nextcloud, None, Some("cloud.x.com".into())).unwrap();
        let id = service.id.clone();
        service.talk = Some(TalkAccount {
            server: "https://cloud.x.com".into(),
            user: "ana".into(),
            uid: "ana".into(),
            site: true,
        });
        let mut inner = Inner::new(Config {
            services: vec![service.clone()],
            ..Config::default()
        });
        inner.locked = false;
        inner.talk.insert(
            id.clone(),
            MailLive {
                status: MailStatus::Ok,
                unread: 0,
                generation: 1,
            },
        );
        assert!(!inner.reader(&id));
        assert!(!inner.can_reply(&id));
        service.talk.as_mut().unwrap().site = false;
        inner.config.services = vec![service];
        assert!(inner.reader(&id));
        assert!(inner.can_reply(&id));
    }

    #[test]
    fn talk_rooms_reply_by_the_api_only_while_connected() {
        use papeo_core::talk::TalkAccount;
        let mut service =
            Service::new(ServiceKind::Nextcloud, None, Some("cloud.x.com".into())).unwrap();
        let id = service.id.clone();
        let mut inner = Inner::new(Config {
            services: vec![service.clone()],
            ..Config::default()
        });
        inner.locked = false;
        let live = |status| MailLive {
            status,
            unread: 0,
            generation: 1,
        };
        // Pelo site (sem o leitor): nada de "Responder" (spec 43, fora do escopo).
        assert!(!inner.can_reply(&id));
        service.talk = Some(TalkAccount {
            server: "https://cloud.x.com".into(),
            user: "ana".into(),
            uid: "ana".into(),
            site: false,
        });
        inner.config.services = vec![service];
        // Conectando ainda: espera o vigia.
        assert!(!inner.can_reply(&id));
        inner.talk.insert(id.clone(), live(MailStatus::Ok));
        assert!(inner.can_reply(&id));
        // R8: senha recusada, sem senha ou servidor fora escondem "Responder".
        for status in [
            MailStatus::Auth,
            MailStatus::NoPassword,
            MailStatus::Offline { detail: "x".into() },
        ] {
            inner.talk.insert(id.clone(), live(status));
            assert!(!inner.can_reply(&id));
        }
        inner.talk.insert(id.clone(), live(MailStatus::Ok));
        // R3/R6: duas salas com o mesmo nome ficam distintas, cada uma com
        // o `open` dela; uma mensagem nova da mesma sala não duplica.
        inner.push_recent_keyed(&id, "Equipe", Some("talk:aaaa1111"), incoming(1));
        inner.push_recent_keyed(&id, "Equipe", Some("talk:bbbb2222"), incoming(2));
        inner.push_recent_keyed(&id, "Equipe (nova)", Some("talk:aaaa1111"), incoming(3));
        let views = inner.recent_views();
        let opens: Vec<(String, Option<String>, bool)> = views
            .iter()
            .map(|v| (v.chat.clone(), v.open.clone(), v.can_reply))
            .collect();
        assert_eq!(
            opens,
            vec![
                ("Equipe (nova)".into(), Some("talk:aaaa1111".into()), true),
                ("Equipe".into(), Some("talk:bbbb2222".into()), true),
            ]
        );
        // Ler pela chave marca só aquela sala.
        inner.mark_read_key(&id, "talk:bbbb2222");
        let unread: Vec<bool> = inner.recent_views().iter().map(|v| v.unread).collect();
        assert_eq!(unread, [true, false]);
        assert_eq!(
            inner.recent_key(&id, "Equipe").as_deref(),
            Some("talk:bbbb2222")
        );
        // Bloqueado: nada sai nas recentes (R2).
        inner.locked = true;
        assert!(inner.recent_views().is_empty());
    }

    #[test]
    fn chats_read_on_the_site_leave_unread() {
        let (mut inner, id) = inner_with_service();
        let old = now_secs() - 60;
        inner.push_recent(&id, "Ana", incoming(old));
        inner.push_recent(&id, "Bruno", incoming(old));
        // Bruno ainda com contador no site; Ana lida (no celular, por ex.).
        let list = vec![("Ana".to_owned(), 0), ("Bruno".to_owned(), 2)];
        assert!(inner.apply_chat_list(&id, &list));
        let by_title: Vec<(String, bool)> = inner
            .recent_views()
            .into_iter()
            .map(|v| (v.chat, v.unread))
            .collect();
        assert!(by_title.contains(&("Ana".to_owned(), false)));
        assert!(by_title.contains(&("Bruno".to_owned(), true)));
        // Nada mudou: não pede para publicar de novo.
        assert!(!inner.apply_chat_list(&id, &list));

        // Mensagem que acabou de chegar: o contador do site pode não ter
        // aparecido ainda, então não conta como lida.
        inner.push_recent(&id, "Ana", incoming(now_secs()));
        inner.apply_chat_list(&id, &list);
        assert!(inner
            .recent_views()
            .iter()
            .any(|v| v.chat == "Ana" && v.unread));

        // Outra conta com o mesmo nome não é afetada.
        let other = "svc-outraconta0".to_owned();
        assert!(!inner.apply_chat_list(&other, &list));
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    #[test]
    fn only_changed_fields_cross_the_bridge() {
        let first = r#"{"rev":7,"services":[{"name":"Messenger","loaded":true}],"locked":false,"active":null}"#;
        let next = first.replace(":7", ":8").replace("null", r#""svc""#);
        let event = state_event(first, &next, 8);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&event).unwrap(),
            serde_json::json!({"baseRev":7,"rev":8,"changes":{"active":"svc"}})
        );
        assert!(event.len() < next.len());
        assert_eq!(state_event("", &next, 8), next);
        assert_eq!(state_event(first, &next, 9), next);
        let locked = next.replace("false", "true");
        assert_eq!(state_event(first, &locked, 8), locked);
        assert_eq!(state_event(&first.replace("false", "true"), &next, 8), next);
    }
}
