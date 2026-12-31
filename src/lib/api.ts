import { scopeOf, type Origin, type AccountScope, type Item as CentralItem } from "./communication/records";
import { stateReceiver, type StateEvent } from "./stateDelta";
import { Channel, invoke } from "@tauri-apps/api/core";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Component } from "svelte";
import { locale, t, tk } from "./i18n.svelte";
import { setTranslator } from "./tasks";
import { createUpdateHold } from "./updateHold";
import type { SplitDir, SplitSide } from "./splitLayout";
import type { BlockIn, DocOut, PickedImage, WriterMeta } from "./writer/types";
export type { SplitDir, SplitSide } from "./splitLayout";

// `tasks.ts` também roda no Node (testes): recebe o tradutor daqui.
setTranslator(t, locale);

export type ServiceKind =
  | "whatsapp"
  | "telegram"
  | "discord"
  | "gmail"
  | "outlook"
  | "email"
  | "custom"
  | "slack"
  | "teams"
  | "nextcloud";
export type MediaPolicy = "ask" | "allow" | "block";
export type LockMethod = "none" | "system" | "pin";
export type Appearance = "system" | "light" | "dark" | "oled";
/** Conteúdo nas notificações: completo · só remetente · oculto. */
export type NotificationPreview = "full" | "sender" | "hidden";
/** ok · dormindo (hibernado) · desconectado (tela de login) · não responde */
export type ServiceStatus = "ok" | "sleeping" | "loggedOut" | "unresponsive";
/** Mundo da conta. Sem valor: aparece em todos os modos. */
export type ServiceContext = "work" | "personal";
/** Modo valendo agora. */
export type Mode = "all" | "work" | "personal";
/** Modo escolhido nas configurações (`auto` segue o expediente). */
export type ModeChoice = Mode | "auto";

export interface ServiceView {
  id: string;
  kind: ServiceKind;
  name: string;
  url: string;
  session: string;
  webviewProfile?: boolean;
  hibernateAfterMinutes: number;
  memoryPolicy: "automatic" | "always" | "onDemand";
  /** Repassa as notificações do site como notificações nativas. */
  notifications: boolean;
  /** Silenciado até este instante (segundos Unix). */
  mutedUntil?: number;
  /** Cor própria (`#rrggbb`); sem ela, a cor do tipo de serviço. */
  color?: string;
  /** Emoji ou até 2 letras no lugar do símbolo do serviço. */
  emoji?: string;
  /** Sem valor: padrão do tipo (mensageiros permitem; sites perguntam). */
  media?: MediaPolicy;
  zoom: number;
  userAgent?: string;
  /** A webview do serviço está em memória (não hibernado). */
  loaded: boolean;
  unread: number;
  status: ServiceStatus;
  /** Minutos desde o último uso nesta sessão (0 = em uso). */
  idleMinutes?: number | null;
  /** Conversa aberta no site (nome no cabeçalho; nas caixas de e-mail, o
   *  assunto do e-mail aberto). Só WhatsApp, Telegram, Gmail, Outlook e Roundcube. */
  chat?: string | null;
  /** Trabalho ou pessoal; sem valor, aparece em todos os modos. */
  context?: ServiceContext;
  /** Faz parte do modo atual (aparece na barra, conta e notifica). */
  inMode: boolean;
  /** Avisos por IMAP (servidor e usuário; a senha nunca vem para cá). */
  mail?: MailAccount;
  /** Situação do IMAP ou do Talk pela API (só contas que os usam). */
  mailStatus?: MailStatus;
  talkGeneration?: number;
  /** Leitor do Talk pela API (spec 29): servidor e usuário; a senha de app nunca vem. */
  talk?: { server: string; user: string; uid: string; site?: boolean } | null;
  /** WhatsApp pelo leitor do Papeo (spec 52), em vez do site. */
  whatsappReader?: boolean;
  /** Abre no leitor de e-mail do Papeo (o site só quando pedido). */
  reader?: boolean;
  /** Servidor de envio (SMTP) usado pelo leitor, `host:porta`. */
  mailSmtp?: string;
  /** Pontos de apoio do site que a página relatou (diagnóstico, spec 14). */
  probes?: ProbeView[];
  /** Tem assinatura formatada (spec 22); o HTML vem por `mailSignature`. */
  signatureRich?: boolean;
  /** Aberta numa janela separada (spec 32). */
  detached?: boolean;
}

/** Ponto de apoio procurado na página do site (spec 14). */
export type Probe = "list" | "search" | "header" | "composer" | "inbox" | "subject";
/** `broken`: ausente há 10 min ou mais; `unknown`: ainda não avaliado. */
export type ProbeState = "found" | "missing" | "broken" | "unknown";
export interface ProbeView {
  probe: Probe;
  state: ProbeState;
}

export const PROBE_LABEL: Record<Probe, string> = {
  list: tk("Lista de conversas"),
  search: tk("Busca"),
  header: tk("Nome da conversa aberta"),
  composer: tk("Campo de texto"),
  inbox: tk("Caixa de Entrada"),
  subject: tk("Assunto do e-mail aberto"),
};

export const PROBE_STATE_LABEL: Record<ProbeState, string> = {
  found: tk("Encontrado"),
  missing: tk("Não encontrado"),
  broken: tk("Não encontrado há 10 min"),
  unknown: tk("Não avaliado"),
};

/** A página da conta perdeu um ponto de apoio há tempo demais. */
export const hasBrokenProbe = (s: ServiceView) => !!s.probes?.some((p) => p.state === "broken");

/** Relatório de diagnóstico já varrido (spec 48). */
export interface DiagnosticReport {
  text: string;
  /** Trechos trocados por `[removido]`. */
  removed: number;
}

export interface MailAccount {
  host: string;
  port: number;
  user: string;
  /** Deixa o site hibernado enquanto o IMAP avisa. */
  sleepSite: boolean;
  /** Conexão comum cifrada com STARTTLS (porta 143), em vez de TLS direto. */
  starttls?: boolean;
  /** Gmail: conta a Caixa de Entrada inteira, não só a aba Principal. */
  wholeInbox?: boolean;
  /** Outlook: login da Microsoft em vez de senha (ausente = senha). */
  auth?: "microsoft";
  /** Assinatura em texto do leitor (ausente = sem assinatura). */
  signature?: string;
  /** Outros endereços da pessoa: ficam fora de "Responder a todos". */
  aliases?: string[];
  /** Regras para e-mails novos, na ordem em que valem (spec 71). */
  rules?: MailRule[];
}

/** Regra de e-mail (spec 71): as condições preenchidas valem juntas. */
export interface MailRule {
  from: string;
  to: string;
  subject: string;
  /** Pasta de destino; vazio não move. */
  folder: string;
  seen: boolean;
  flagged: boolean;
  enabled: boolean;
}

/** Resultado de "Aplicar agora". */
export interface MailRuleRun {
  moved: number;
  marked: number;
  /** Ficaram mensagens para outra rodada. */
  more: boolean;
  /** Pastas de destino que não existem ou recusaram. */
  failed: string[];
  /** O servidor recusou marcar como lida ou com estrela. */
  unmarked: boolean;
  /** UIDs que saíram da Caixa de Entrada, e a geração dela. */
  gone: number[];
  validity: MailValidity;
}

/** Filtros da pesquisa (spec 66); datas `AAAA-MM-DD`, vazio não filtra. */
export interface MailSearchTerms {
  from: string;
  /** Para ou Cc. */
  to: string;
  subject: string;
  since: string;
  until: string;
}

/** Remetente que pede atenção (spec 70): o nome é de um conhecido, ou mostra
 * outro endereço (`email`). */
export interface MailSuspicion {
  kind: "known" | "shown";
  email: string;
}

/** Para ligar ou alterar; senha vazia mantém a guardada. */
export interface MailRelay {
  host:string;
  port:number;
  starttls:boolean;
  user:string;
}
export interface RelayView { automatic:MailRelay; custom:MailRelay|null }
export type RelayAction = {kind:"view"|"automatic"}
  | {kind:"test";relay:MailRelay|null;password:string|null}
  | {kind:"save";relay:MailRelay;password:string|null};

export interface MailInput extends MailAccount {
  password?: string;
}

export type MailStatus =
  | { state: "connecting" }
  | { state: "ok" }
  | { state: "offline"; detail: string }
  | { state: "auth" }
  | { state: "noPassword" };

/** Contas que aceitam avisos por IMAP: Gmail e outros com usuário e senha;
 *  o Outlook só com o login da Microsoft. */
export function supportsMailWatch(kind: ServiceKind): boolean {
  return kind === "gmail" || kind === "email" || kind === "outlook";
}

export const GMAIL_IMAP = { host: "imap.gmail.com", port: 993 };

/** Servidores IMAP conhecidos (todos com TLS direto na porta 993). `domains`:
 *  endereços de e-mail que já indicam o provedor. */
export interface MailPreset {
  id: string;
  label: string;
  host: string;
  /** Dica curta mostrada ao escolher. */
  note?: string;
  domains?: string[];
  /** Webmail do provedor (para "Abrir no site"). */
  webmail?: string;
}

export const MAIL_PRESETS: MailPreset[] = [
  {
    id: "locaweb",
    webmail: "https://webmail-seguro.com.br/",
    label: "Locaweb",
    host: "email-ssl.com.br",
    note: tk("Use o e-mail completo como usuário."),
  },
  {
    id: "kinghost",
    label: "KingHost",
    host: "imap.kinghost.net",
    note: tk("Em domínio de revenda, o servidor é imap.uni5.net."),
  },
  { id: "hostinger",
    webmail: "https://mail.hostinger.com/", label: "Hostinger", host: "imap.hostinger.com", note: tk("Use o e-mail completo como usuário.") },
  {
    id: "uol",
    webmail: "https://email.uol.com.br/",
    label: "UOL",
    host: "imap.uol.com.br",
    note: tk("Ative o IMAP no webmail do UOL: Configurações → IMAP."),
    domains: ["uol.com.br"],
  },
  {
    id: "bol",
    webmail: "https://email.bol.uol.com.br/",
    label: "BOL",
    host: "imap.bol.com.br",
    note: tk("O BOL só libera IMAP no plano pago."),
    domains: ["bol.com.br"],
  },
  { id: "terra",
    webmail: "https://mail.terra.com.br/", label: "Terra", host: "imap.terra.com.br", domains: ["terra.com.br"] },
  {
    id: "yahoo",
    webmail: "https://mail.yahoo.com/",
    label: "Yahoo",
    host: "imap.mail.yahoo.com",
    note: tk("O Yahoo pede uma senha de app, criada na segurança da conta."),
    domains: ["yahoo.com", "yahoo.com.br", "ymail.com"],
  },
  {
    id: "icloud",
    webmail: "https://www.icloud.com/mail/",
    label: "iCloud",
    host: "imap.mail.me.com",
    note: tk("O iCloud pede uma senha de app, criada em account.apple.com."),
    domains: ["icloud.com", "me.com", "mac.com"],
  },
];

/** Webmail para "Abrir no site": o do provedor ou `webmail.<domínio>`. */
export function webmailFor(address: string, preset?: MailPreset): string {
  if (preset?.webmail) return preset.webmail;
  const domain = address.trim().toLowerCase().split("@")[1] ?? "";
  return /^[a-z0-9.-]+\.[a-z]{2,}$/.test(domain) ? `https://webmail.${domain}/` : "";
}

/** Provedor reconhecido pelo domínio do endereço de e-mail. */
export function presetForAddress(address: string): MailPreset | undefined {
  const domain = address.trim().toLowerCase().split("@")[1];
  return domain ? MAIL_PRESETS.find((p) => p.domains?.includes(domain)) : undefined;
}

export type Repeat = "daily" | "weekdays" | "weekly" | "monthly";

export const REPEAT_OPTIONS: { value: Repeat; label: string }[] = [
  { value: "daily", label: tk("Todo dia") },
  { value: "weekdays", label: tk("Dias úteis") },
  { value: "weekly", label: tk("Toda semana") },
  { value: "monthly", label: tk("Todo mês") },
];

/** Tarefa; com `remindAt`, é um lembrete. */
export interface Task {
  id: string;
  text: string;
  done: boolean;
  /** Segundos Unix. */
  doneAt?: number;
  /** Dia em que vence (`AAAA-MM-DD`, data local). */
  due?: string;
  /** Quando avisar (segundos Unix). */
  remindAt?: number;
  reminded?: number;
  /** `Contact.id`; sem valor = tarefa solta. */
  contact?: string;
  /** Repete (concluir passa para a próxima vez). */
  repeat?: Repeat;
  createdAt: number;
  updatedAt: number;
}

/** Conversa de uma conta (`chat` vazio = a conta inteira) e a anotação dela. */
export interface Contact {
  id: string;
  serviceId: string;
  serviceKind: string;
  serviceName: string;
  chat: string;
  note: string;
  updatedAt: number;
}

export interface Organizer {
  tasks: Task[];
  contacts: Contact[];
}

export const EMPTY_ORGANIZER: Organizer = { tasks: [], contacts: [] };

/** Conversa a ligar: conta + nome da conversa ("" = a conta inteira). */
export interface ChatLink {
  serviceId: string;
  chat: string;
}

/** `last` em segundos Unix; 0: nenhuma cópia ainda. */
export interface AutoBackup {
  dir: string | null;
  last: number;
  error: string | null;
}

export interface TaskFields {
  text: string;
  due?: string | null;
  remindAt?: number | null;
  /** Liga a esta conversa… */
  link?: ChatLink | null;
  /** …ou mantém este contato. Sem os dois: tarefa solta. */
  contactId?: string | null;
  repeat?: Repeat | null;
}

export interface QuietHours {
  enabled: boolean;
  /** Minutos desde a meia-noite. */
  start: number;
  end: number;
}

export interface WorkHours {
  /** 0 = domingo … 6 = sábado. */
  days: number[];
  /** Minutos desde a meia-noite. */
  start: number;
  end: number;
}

export interface Settings {
  dndUntil?: number | null;
  quietHours: QuietHours;
  downloadsDir?: string | null;
  closeToTray: boolean;
  startHidden: boolean;
  openOnNotificationFocus: boolean;
  notificationPreview: NotificationPreview;
  /** Esconde a janela em capturas e no compartilhamento de tela. */
  protectScreen: boolean;
  /** `afterMinutes` 0 = ao esconder a janela. */
  lock: { enabled: boolean; afterMinutes: number };
  appearance: Appearance;
  /** `noticeSeen` falso: o aviso da verificação ainda não foi mostrado. */
  /** `auto`: instala sozinho (spec 10, R8); `autoAsked`: a pessoa já
   * respondeu se quer isso. */
  updates: { check: boolean; noticeSeen: boolean; auto: boolean; autoAsked: boolean };
  /** Recarrega serviço em segundo plano acima deste uso (MB); 0 = desligado. */
  reloadAboveMb: number;
  memoryProfile: "performance" | "balanced" | "economy";
  memoryBudgetMb: number;
  /** Links que os sites abrem fora: navegador padrão ou prévia do Papeo. */
  openLinks: LinkTarget;
  /** Anexos baixados nos serviços: salvar direto ou visualizar antes. */
  attachments: AttachmentMode;
  /** Mensagens de voz: som original, limpeza do Papeo ou redução do sistema (macOS). */
  voiceCapture: VoiceCapture;
  /** Textos salvos para a resposta rápida, chamados com "/". */
  quickReplies: QuickReply[];
  mode: ModeChoice;
  /** Expediente do modo automático. */
  workHours: WorkHours;
  /** Hiberna as contas fora do modo atual. */
  sleepOutsideMode: boolean;
  /** Moldura com a cor da conta em volta do site aberto. */
  accountFrame: boolean;
  /** Modo de diagnóstico: aviso na barra do topo quando o site muda (spec 14). */
  diagnostics: boolean;
  /** Espera antes de o leitor enviar um e-mail, para desfazer (0, 5, 10 ou 20 s). */
  mailUndoSecs: number;
  /** Onde o leitor abre o editor: abas no leitor ou janela própria (spec 38). */
  mailCompose: "tab" | "window";
  /** Lista do leitor agrupada em conversas (spec 40). */
  mailThreads: boolean;
  /** Guardar, cifradas, as mensagens lidas para ler sem rede (spec 42). */
  mailOffline: boolean;
  /** Espaço do e-mail sem rede: total ou por conta (spec 49). */
  mailOfflineQuota: MailOfflineQuota;
  /** Resumo do que chegou durante o não perturbe (spec 17). */
  silenceSummary: boolean;
  /** Tempo de uso por conta (spec 33). */
  usageTracking: boolean;
  /** Busca global pede ao servidor de e-mail (spec 47 R19). */
  mailGlobalSearch: boolean;
  /** Ordem dos cartões do Início (spec 34; ids de `homeCards.ts`). */
  homeOrder: string[];
  /** Cartões do Início escondidos (spec 34). */
  homeHidden: string[];
  /** Idioma: o do sistema, português ou inglês (spec 20). */
  language: Language;
  /** Autor das anotações de PDF (spec 37 R12): `null` ainda não perguntado,
   *  vazio sem autor. */
  annotationAuthor: string | null;
}

export type Language = "system" | "pt" | "en";

/** O que uma conta recebeu durante o silêncio. */
export interface SilencedAccount {
  serviceId: string;
  count: number;
  /** Conversas, a mais recente primeiro (vazia com a prévia oculta). */
  chats: string[];
}

export interface SilenceSummary {
  since: number;
  until: number;
  total: number;
  accounts: SilencedAccount[];
}

export interface QuickReply {
  /** Atalho curto, sem "/" (pode ficar vazio). */
  shortcut: string;
  text: string;
}

export type LinkTarget = "browser" | "preview";
export type AttachmentMode = "save" | "preview";
export type VoiceCapture = "instant" | "enhanced" | "clean";

export type UpdateStatus =
  | { state: "idle" | "checking" | "upToDate" }
  | {
      state: "available";
      version: string;
      notes?: string | null;
      notesEn?: string | null;
      /** Publicação da versão (segundos Unix): a instalação sozinha espera um dia. */
      seen?: number | null;
      /** Por que a última instalação sozinha falhou. */
      autoError?: string | null;
    }
  | { state: "installing"; percent?: number | null }
  | { state: "failed"; message: string };

export interface DownloadEntry {
  id: number;
  serviceId: string;
  fileName: string;
  state: "downloading" | "done" | "failed";
  at: number;
}

/** Tela dividida (specs 30 e 44): 2 ou 3 contas; `active` é uma delas. */
export interface Split {
  /** Lado a lado (`columns`) ou um sobre o outro (`rows`). */
  dir: SplitDir;
  /** Contas na ordem da tela. */
  panes: string[];
  /** Fração acumulada até cada divisor (`panes.length - 1` valores). */
  ratios: number[];
  /** Área pequena demais: só o painel em foco aparece. */
  collapsed: boolean;
}

export interface Snapshot {
  services: ServiceView[];
  active: string | null;
  split: Split | null;
  totalUnread: number;
  settings: Settings;
  dndActive: boolean;
  autostart: boolean;
  downloads: DownloadEntry[];
  downloadsDir: string;
  /** Bloqueado: só a tela de desbloqueio aparece. */
  locked: boolean;
  /** Há como desbloquear: PIN do Papeo ou autenticação do sistema. */
  lockAvailable: boolean;
  /** Como o bloqueio confirma a identidade (o PIN do Papeo tem prioridade). */
  lockMethod: LockMethod;
  /** Touch ID/senha do Mac ou Windows Hello disponíveis. */
  systemAuth: boolean;
  update: UpdateStatus;
  appVersion: string;
  /** A configuração não pôde ser gravada no lugar: o que mudar nesta sessão
   *  não fica (arquivo preso ou de uma versão mais nova do Papeo). */
  configProvisional: boolean;
  /** Conversas com mensagens recentes, mais nova primeiro. Só na memória;
   * vazia com o app bloqueado ou a prévia oculta. */
  recent: RecentChat[];
  /** Resumo do último silêncio, até fechar o cartão (vazio bloqueado). */
  silenceSummary: SilenceSummary | null;
  /** Tarefas abertas atrasadas e para hoje (zero com o app bloqueado). */
  tasks: { overdue: number; today: number };
  /** Modo valendo agora. */
  mode: Mode;
  /** Trocado à mão no automático (vale até o expediente mudar). */
  modeManual: boolean;
  /** Versão do estado: um estado com versão menor que a atual chegou atrasado. */
  rev: number;
  /** Idioma efetivo (spec 20); ausente no estado vazio de antes da carga. */
  lang?: "pt" | "en";
}

export interface ChatMessage {
  body: string;
  /** Segundos Unix. */
  at: number;
  /** Enviada por você pelo Papeo (resposta rápida). */
  mine: boolean;
}

export interface RecentChat {
  serviceId: string;
  /** Nome da conversa (contato ou grupo) para exibir; pode vir encurtado. */
  title: string;
  /** Nome completo, usado para abrir e responder. */
  chat: string;
  /** Última mensagem recebida; vazia com a prévia "só remetente". */
  body: string;
  /** Última atividade (segundos Unix). */
  at: number;
  /** Mais antiga primeiro; vazia com a prévia "só remetente". */
  messages: ChatMessage[];
  /** WhatsApp/Telegram, e o Talk conectado ao leitor (spec 43): dá para responder pela mini janela. */
  canReply: boolean;
  /** Conversa exata para abrir e responder (`talk:<token>` no Talk); sem valor, pelo nome. */
  open?: string;
  /** Mensagem recebida depois da última vez que a conversa foi vista. */
  unread: boolean;
}

/** Limite de texto da resposta rápida (igual ao backend). */
export const MAX_REPLY_CHARS = 4096;

/** Segundos de uso de uma conta (spec 33). */
export interface UsageRow {
  id: string;
  secs: number;
}

/** Tempo de uso de hoje e dos últimos 7 dias, do maior para o menor. */
export interface UsageView {
  today: UsageRow[];
  week: UsageRow[];
}

export interface MemoryReport {
  /** Bytes por serviço carregado. */
  services: Record<string, number>;
  app: number;
}

export interface Area {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const EMPTY_SNAPSHOT: Snapshot = {
  split: null,
  services: [],
  active: null,
  totalUnread: 0,
  settings: {
    dndUntil: null,
    quietHours: { enabled: false, start: 22 * 60, end: 7 * 60 },
    downloadsDir: null,
    closeToTray: true,
    startHidden: true,
    openOnNotificationFocus: true,
    notificationPreview: "full",
    protectScreen: false,
    lock: { enabled: false, afterMinutes: 5 },
    appearance: "system",
    updates: { check: true, noticeSeen: false, auto: false, autoAsked: false },
    reloadAboveMb: 2048,
    memoryProfile: "performance",
    memoryBudgetMb: 0,
    openLinks: "browser",
    attachments: "save",
    voiceCapture: "instant",
    quickReplies: [],
    mode: "all",
    workHours: { days: [1, 2, 3, 4, 5], start: 9 * 60, end: 18 * 60 },
    sleepOutsideMode: false,
    accountFrame: true,
    diagnostics: false,
    mailUndoSecs: 5,
    mailCompose: "tab",
    mailThreads: false,
    mailOffline: false,
    mailOfflineQuota: { mode: "perAccount", totalMb: 200, accounts: {} },
    silenceSummary: true,
    usageTracking: false,
    mailGlobalSearch: true,
    homeOrder: [],
    homeHidden: [],
    language: "system",
    annotationAuthor: null,
  },
  dndActive: false,
  autostart: false,
  downloads: [],
  downloadsDir: "",
  locked: false,
  lockAvailable: false,
  lockMethod: "none",
  systemAuth: false,
  update: { state: "idle" },
  appVersion: "",
  configProvisional: false,
  recent: [],
  silenceSummary: null,
  tasks: { overdue: 0, today: 0 },
  mode: "all",
  modeManual: false,
  rev: 0,
};

export const api = {
  getState: () => invoke<Snapshot>("get_state"),
  /** `reader`: e-mail no leitor do Papeo (IMAP) em vez do site (spec 23). */
  addService: (kind: ServiceKind, name?: string, url?: string, reader = false) =>
    invoke<Snapshot>("add_service", { kind, name: name ?? null, url: url ?? null, reader }),
  removeService: (id: string) => invoke<Snapshot>("remove_service", { id }),
  customizeService: (
    id: string,
    name: string,
    color: string | null,
    emoji: string | null,
    context: ServiceContext | null,
  ) => invoke<Snapshot>("customize_service", { id, name, color, emoji, context }),
  moveService: (id: string, to: number) => invoke<Snapshot>("move_service", { id, to }),
  setHibernation: (id: string, minutes: number, policy?: ServiceView["memoryPolicy"]) =>
    invoke<Snapshot>("set_hibernation", { id, minutes, policy }),
  setMailAccount: (id: string, account: MailInput | null) =>
    invoke<Snapshot>("set_mail_account", { id, account }),
  /** Abre o login da Microsoft no navegador e liga os avisos do Outlook. */
  mailMicrosoftLogin: (id: string, sleepSite: boolean) =>
    invoke<Snapshot>("mail_microsoft_login", { id, sleepSite }),
  /** Desiste do login da Microsoft aberto no navegador. */
  mailMicrosoftCancel: () => invoke<void>("mail_microsoft_cancel"),
  mailRelay: (s:ServiceView,action:RelayAction) => invoke<RelayView>("mail_relay",{scope:scopeOf(s),action}),
  mailFolders: (s: ServiceView, refresh = false) => invoke<MailFolder[]>("mail_folders", { scope: scopeOf(s), refresh }),
  /** Não lidas por pasta (spec 40); `null`: a conexão estava ocupada. */
  mailFolderCounts: (id: string) => invoke<MailFolder[] | null>("mail_folder_counts", { id }),
  /** Ler sem rede (spec 42): UIDs guardados, uso, apagar e adiantar. */
  mailOfflineIndex: (id: string) => invoke<MailStoredUids[]>("mail_offline_index", { id }),
  mailOfflineUsage: () => invoke<MailOfflineReport>("mail_offline_usage"),
  mailOfflineClear: (id: string) => invoke<void>("mail_offline_clear", { id }),
  /** O que a cota tiraria de cada conta, sem apagar (spec 49, R7). */
  mailOfflineTrimPreview: (quota: MailOfflineQuota) =>
    invoke<MailOfflineFreed[]>("mail_offline_trim_preview", { quota }),
  /** Um passo do adiantamento a partir das `skip` mais novas (spec 49, R8). */
  mailPrefetch: (id: string, skip = 0) => invoke<MailPrefetchStep>("mail_prefetch", { id, skip }),
  /** Até 50 mensagens depois das `skip` mais novas (rolagem infinita). */
  /** `validity`: geração da lista na tela (UIDVALIDITY), conferida a
   * partir da segunda leva; outra geração dá erro `isStaleMail`. */
  mailList: (
    s: ServiceView,
    folder: string,
    skip: number,
    query: string,
    filter: MailFilter = "all",
    validity: MailValidity = null,
    hub = false,
    terms: MailSearchTerms | null = null,
  ) => invoke<MailPage>("mail_list", { scope: scopeOf(s), folder, skip, query, filter, validity, hub, terms }),
  /** Quantas mensagens de uma pasta batem com a pesquisa (spec 66, R3). */
  mailSearchFolder: (s: ServiceView, folder: string, query: string, filter: MailFilter, terms: MailSearchTerms) =>
    invoke<number>("mail_search_folder", { scope: scopeOf(s), folder, query, filter, terms }),
  /** Se o remetente pede atenção (spec 70); só olha os contatos guardados. */
  mailSenderCheck: (s: ServiceView, from: MailAddr) =>
    invoke<MailSuspicion | null>("mail_sender_check", { scope: scopeOf(s), from }),
  /** "Conheço este endereço": o aviso não volta para ele. */
  mailSenderKnown: (s: ServiceView, from: MailAddr) =>
    invoke<void>("mail_sender_known", { scope: scopeOf(s), from }),
  /** Responde ao convite (spec 69); o texto, se vier, é para mostrar (a
   * resposta pode ter saído sem confirmação do servidor). */
  mailInvitationReply: (
    s: ServiceView,
    folder: string,
    uid: number,
    validity: MailValidity,
    answer: import("./mail/invitation").InvitationAnswer,
  ) => invoke<string | null>("mail_invitation_reply", { scope: scopeOf(s), folder, uid, validity, answer }),
  /** Regras para e-mails novos de uma conta (spec 71). */
  setMailRules: (id: string, rules: MailRule[]) => invoke<Snapshot>("set_mail_rules", { id, rules }),
  /** Aplica as regras salvas na Caixa de Entrada inteira. */
  mailApplyRules: (s: ServiceView) => invoke<MailRuleRun>("mail_apply_rules", { scope: scopeOf(s) }),
  /** Abre o evento do convite no calendário do computador (spec 74); `false`:
   * nenhum programa abriu, o arquivo ficou em Downloads. */
  mailInvitationCalendar: (s: ServiceView, folder: string, uid: number, validity: MailValidity) =>
    invoke<boolean>("mail_invitation_calendar", { scope: scopeOf(s), folder, uid, validity }),
  /** Pastas (spec 73): criar devolve o caminho; `notice`, algo que não
   * acompanhou o nome novo. */
  mailFolderCreate: (s: ServiceView, parent: string | null, name: string) =>
    invoke<string>("mail_folder_create", { scope: scopeOf(s), parent, name }),
  mailFolderRename: (s: ServiceView, folder: string, name: string) =>
    invoke<{ path: string; notice: string | null }>("mail_folder_rename", { scope: scopeOf(s), folder, name }),
  mailFolderDelete: (s: ServiceView, folder: string) =>
    invoke<void>("mail_folder_delete", { scope: scopeOf(s), folder }),
  /** Sem `seen`, só conta; com ele, apaga para sempre o que foi contado. */
  mailFolderEmpty: (s: ServiceView, folder: string, seen: MailEmptying | null = null) =>
    invoke<MailEmptying>("mail_folder_empty", { scope: scopeOf(s), folder, seen }),
  /** Pastas e mais novas guardadas no disco da última vez (spec 27). */
  mailCached: (s: ServiceView) => invoke<MailCache>("mail_cached", { scope: scopeOf(s) }),
  /** Busca global (spec 47): até 5 da Caixa de Entrada e dos Enviados, sem gravar nada. */
  mailSearchSession: (end: number | null = null) => invoke<number>("mail_search_session", { end }),
  mailSearchGlobal: (s: ServiceView, query: string, ticket: number) =>
    invoke<MailGlobalSearch>("mail_search_global", { scope: scopeOf(s), query, ticket }),
  /** Abre o leitor da conta na mensagem (spec 47 R13); outra geração procura pelo assunto. */
  mailReveal: (id: string, folder: string, uid: number, validity: MailValidity, subject: string, hub?: ServiceView) =>
    invoke<Snapshot>("mail_reveal", { id, folder, uid, validity, subject, scope: hub ? scopeOf(hub) : null }),
  /** Abre a mensagem (e a marca como lida). */
  /** `size`: o da lista; e-mail grande abre sem baixar os anexos (spec 28). */
  /** Toda ação por UID leva a geração (`validity`) da lista ou mensagem
   * de onde veio; outra geração no servidor: nada é feito (`isStaleMail`). */
  mailOpen: (s: ServiceView, folder: string, uid: number, validity: MailValidity, peek = false, size?: number) =>
    invoke<MailMessage>("mail_open", { scope: scopeOf(s), folder, uid, peek, size: size ?? null, validity }),
  mailSetFlag: (
    s: ServiceView,
    folder: string,
    uids: number[],
    flag: "seen" | "flagged",
    on: boolean,
    validity: MailValidity,
  ) => invoke<void>("mail_set_flag", { scope: scopeOf(s), folder, uids, flag, on, validity }),
  /** `target`: caminho da pasta ou `role:archive`, `role:junk`, `role:inbox`. */
  /** Devolve os UIDs novos no destino (para desfazer); vazio se o servidor não diz. */
  mailMove: (s: ServiceView, folder: string, uids: number[], target: string, validity: MailValidity) =>
    invoke<MailMoved>("mail_move", { scope: scopeOf(s), folder, uids, target, validity }),
  /** Como `mailMove` (para a Lixeira); vazio quando apaga de vez. */
  mailDelete: (s: ServiceView, folder: string, uids: number[], validity: MailValidity) =>
    invoke<MailMoved>("mail_delete", { scope: scopeOf(s), folder, uids, validity }),
  mailMarkAllRead: (s: ServiceView, folder: string) => invoke<void>("mail_mark_all_read", { scope: scopeOf(s), folder }),
  /** Salva o anexo na pasta de downloads; devolve o caminho. */
  mailSaveAttachment: (scope: AccountScope, folder: string, uid: number, index: number, validity: MailValidity) =>
    invoke<string>("mail_save_attachment", { scope, folder, uid, index, validity }),
  /** Transcreve neste computador um anexo de áudio (spec 59). */
  mailTranscribe: (scope: AccountScope, folder: string, uid: number, index: number, validity: MailValidity, ticket: number) =>
    invoke<string>("mail_transcribe", { scope, folder, uid, index, validity, ticket }),
  /** Salva vários anexos numa pasta nova em Downloads, com o nome do
   * assunto (spec 24); devolve o caminho da pasta. */
  mailSaveAttachments: (
    scope: AccountScope,
    folder: string,
    uid: number,
    indices: number[],
    subject: string,
    validity: MailValidity,
  ) => invoke<string>("mail_save_attachments", { scope, folder, uid, indices, subject, validity }),
  /** Abre o anexo na janela de visualização (spec 21); `false`: tipo sem
   * visualização (salve em Downloads). */
  /** Anexos da original para encaminhar (spec 42, R27–R29). */
  mailForwardAttachments: (scope: AccountScope, folder: string, uid: number, indices: number[], validity: MailValidity) =>
    invoke<MailForwardAttachment[]>("mail_forward_attachments", { scope, folder, uid, indices, validity }),
  mailPreviewAttachment: (scope: AccountScope, folder: string, uid: number, index: number, validity: MailValidity) =>
    invoke<boolean>("mail_preview_attachment", { scope, folder, uid, index, validity }),
  /** Endereços que a conta já usou e combinam com `query` (spec 25). */
  mailContacts: (id: string, query: string) => invoke<MailAddr[]>("mail_contacts", { id, query }),
  mailRevealFile: (path: string) => invoke<void>("mail_reveal_file", { path }),
  mailSend: (id: string, draft: MailDraft) => invoke<void>("mail_send", { id, draft }),
  /** Salva o rascunho na pasta Rascunhos do servidor; devolve o token dele. */
  mailSaveDraft: (id: string, draft: MailDraft) => invoke<string>("mail_save_draft", { id, draft }),
  /** Abre o editor da conta numa janela própria (spec 38, R4). `start` é o
   * `ComposeStart` do editor. */
  mailComposeWindow: (id: string, start: object) => invoke<void>("mail_compose_window", { id, start }),
  /** Na janela do editor: conta e conteúdo inicial (uma vez só). */
  mailComposeStart: () => invoke<{ id: string; start: object }>("mail_compose_start"),
  /** Na janela do editor: terminou (fecha a janela). */
  mailComposeClose: () => invoke<void>("mail_compose_close"),
  /** Abre a mensagem numa janela própria (spec 55, R1); com `print`, a
   * janela já abre o diálogo de impressão (R4). */
  mailViewWindow: (scope: AccountScope, opening: Omit<MailViewOpening, "id" | "owner">) => invoke<void>("mail_view_window", { scope, opening }),
  /** O que a janela que chama deve mostrar (uma vez). */
  mailViewStart: () => invoke<MailViewOpening | { waitingFor: string }>("mail_view_start"),
  /** O pedido da conta vale até o fim da preparação do quadro e é de uso único. */
  mailViewPrint: (step: "automatic" | "manual" | "finish", seq: number) =>
    invoke<boolean>("mail_view_print", { step, seq }),
  /** Na janela do editor: há texto ainda não salvo (fechar não força).
   * `stopQuit`: o "Fechar" pedido pela saída do app falhou; a saída para. */
  mailComposeDirty: (dirty: boolean, stopQuit = false) =>
    invoke<void>("mail_compose_dirty", { dirty, stopQuit }),
  mailDiscardDraft: (scope: AccountScope, token: string | null, replaces: MailDraft["replaces"]) =>
    invoke<void>("mail_discard_draft", { scope, token, replaces: replaces ?? null }),
  mailOpenDraft: (s: ServiceView, folder: string, uid: number, validity: MailValidity) =>
    invoke<MailOpenedDraft>("mail_open_draft", { scope: scopeOf(s), folder, uid, validity }),
  /** Responde ao pedido de confirmação de leitura (spec 56): `send` envia a
   * confirmação; sem ele, só registra que a pessoa não quis. Sem erro, o
   * pedido está respondido; o texto, se vier, é para mostrar (já tinha sido
   * respondido, ou a confirmação pode ter saído sem resposta do servidor). */
  mailReceipt: (scope: AccountScope, folder: string, uid: number, validity: MailValidity, send: boolean) =>
    invoke<string | null>("mail_receipt", { scope, folder, uid, validity, send }),
  /** Confere e agenda o envio para o fim da espera (spec 16). */
  mailSendLater: (id: string, draft: MailDraft) => invoke<MailHold>("mail_send_later", { id, draft }),
  /** Desfaz o envio em espera; `null` se ele já saiu. */
  mailSendCancel: (holdId: string) => invoke<MailDraft | null>("mail_send_cancel", { holdId }),
  /** Envios da conta ainda na espera (o "Desfazer" de qualquer janela). */
  mailSendWaiting: (id: string) => invoke<MailWaiting[]>("mail_send_waiting", { id }),
  /** E-mails guardados da conta que ainda não voltaram ao editor. */
  mailUnsent: (id: string) => invoke<MailUnsent[]>("mail_unsent", { id }),
  /** O e-mail guardado voltou ao editor: apaga o arquivo. */
  mailUnsentTaken: (holdId: string) => invoke<void>("mail_unsent_taken", { holdId }),
  /** Agenda o envio (spec 41) para `at` (segundos Unix). */
  mailSchedule: (id: string, draft: MailDraft, at: number) =>
    invoke<MailScheduled>("mail_schedule", { id, draft, at }),
  /** Agendados da conta, pela hora. */
  mailScheduled: (s: ServiceView) => invoke<MailScheduled[]>("mail_scheduled", { scope: scopeOf(s) }),
  mailScheduleCancel: (s: ServiceView, schedId: string) =>
    invoke<void>("mail_schedule_cancel", { scope: scopeOf(s), schedId }),
  /** Tira da fila e devolve o e-mail para o editor. */
  mailScheduleEdit: (s: ServiceView, schedId: string) =>
    invoke<MailDraft>("mail_schedule_edit", { scope: scopeOf(s), schedId }),
  /** Tira da fila e envia agora, pela espera para desfazer. */
  mailScheduleNow: (s: ServiceView, schedId: string) =>
    invoke<MailHold>("mail_schedule_now", { scope: scopeOf(s), schedId }),
  /** Assinatura: texto e, se houver, a formatada (spec 22); `html` nulo
   * guarda só o texto. */
  setMailSignature: (id: string, signature: string, html: string | null = null) =>
    invoke<Snapshot>("set_mail_signature", { id, signature, html }),
  /** Outros endereços da pessoa naquela conta (spec 09, R20). */
  setMailAliases: (id: string, aliases: string[]) => invoke<Snapshot>("set_mail_aliases", { id, aliases }),
  /** Assinatura para o editor (a formatada não vem no estado). */
  mailSignature: (id: string) => invoke<{ text: string; html: string }>("mail_signature", { id }),
  /** Conta com o leitor: mostra o site (`true`) ou volta ao leitor. */
  mailShowSite: (id: string, site: boolean) => invoke<Snapshot>("mail_show_site", { id, site }),
  // ---- WhatsApp pelo leitor do Papeo (spec 52)
  waState: (id: string) => invoke<WaLink>("wa_state", { id }),
  /** Começa a vincular: QR (ou o código, com `phone`) chega por `onWaState`. */
  waLink: (id: string, phone?: string, verify = false) =>
    invoke<void>("wa_link", { id, phone: phone ?? null, verify }),
  waLinkCancel: (id: string) => invoke<void>("wa_link_cancel", { id }),
  waUnlink: (id: string) => invoke<Snapshot>("wa_unlink", { id }),
  waUseSite: (id: string) => invoke<Snapshot>("wa_use_site", { id }),
  waChats: (id: string) => invoke<WaChat[]>("wa_chats", { id }),
  waMessages: (id: string, chat: string, before?: string) =>
    invoke<WaMsg[]>("wa_messages", { id, chat, before: before ?? null }),
  /** Pede ao celular as mensagens anteriores às guardadas (spec 54); a
   * resposta chega por `onWaOlder`. */
  waOlder: (id: string, chat: string) => invoke<void>("wa_older", { id, chat }),
  /** "Guardar até 10.000 mensagens" na conversa (spec 54, R7). */
  waKeepMore: (id: string, chat: string, on: boolean) => invoke<void>("wa_keep_more", { id, chat, on }),
  waOpen: (id: string, chat: string | null) => invoke<void>("wa_open", { id, chat }),
  waRead: (id: string, chat: string) => invoke<void>("wa_read", { id, chat }),
  /** Envia texto (citando `quote`), com as pessoas citadas com "@" (R43). */
  waSend: (id: string, chat: string, text: string, quote?: string | null, mentions?: string[]) =>
    invoke<WaMsg>("wa_send", { id, chat, text, quote: quote ?? null, mentions: mentions ?? [] }),
  /** Envia bytes (arrastado, colado ou gravado, R47 e R48): foto pelo nome,
   * documento, ou mensagem de voz (`voice`: WebM/Opus do microfone). */
  waUploadBytes: (
    id: string,
    chat: string,
    name: string,
    data: Uint8Array,
    opts: { caption?: string | null; quote?: string | null; voice?: boolean } = {},
  ) =>
    invoke<WaMsg>(
      "wa_upload_bytes",
      packUpload({ id, chat, name, caption: opts.caption ?? null, quote: opts.quote ?? null, voice: !!opts.voice }, data),
    ),
  /** Avisa ao outro lado que está digitando, gravando ou parou (R42). */
  waTyping: (id: string, chat: string, state: "typing" | "recording" | "idle") =>
    invoke<void>("wa_typing", { id, chat, state }),
  /** Conversa aberta e à vista no leitor: aparece disponível (R2, R42). */
  waActive: (id: string, active: boolean) => invoke<void>("wa_active", { id, active }),
  /** Vota ou troca o voto (sem opções tira) numa enquete (R44). */
  waPollVote: (id: string, chat: string, msg: string, options: string[]) =>
    invoke<WaMsg>("wa_poll_vote", { id, chat, msg, options }),
  /** Busca nas mensagens guardadas da conversa (R46). */
  waSearch: (id: string, chat: string, query: string) => invoke<WaFound[]>("wa_search", { id, chat, query }),
  /** Dados da conversa (R49): recado, participantes, mídia, documentos e links. */
  waChatInfo: (id: string, chat: string) => invoke<WaChatInfo>("wa_chat_info", { id, chat }),
  waBlock: (id: string, chat: string, on: boolean) => invoke<void>("wa_block", { id, chat, on }),
  waLeaveGroup: (id: string, chat: string) => invoke<void>("wa_leave_group", { id, chat }),
  /** Cria uma enquete (R51): pergunta, 2 a 12 opções, várias respostas ou uma. */
  waPollCreate: (id: string, chat: string, question: string, options: string[], multi: boolean) =>
    invoke<WaMsg>("wa_poll_create", { id, chat, question, options, multi }),
  /** Meu perfil (R53): nome, recado, número e foto (`data:`). */
  waProfile: (id: string) => invoke<WaProfile>("wa_profile", { id }),
  waProfileSet: (id: string, change: WaProfileChange) => invoke<void>("wa_profile_set", { id, change }),
  /** Troca a foto do perfil (`chat` nulo) ou do grupo (R53, R55): JPEG já recortado. */
  waPhotoBytes: (id: string, chat: string | null, jpeg: Uint8Array) =>
    invoke<void>("wa_photo_bytes", packUpload({ id, chat }, jpeg)),
  /** Muda os dados ou as temporárias da conversa (R55). */
  waChatSet: (id: string, chat: string, change: WaChatChange) => invoke<void>("wa_chat_set", { id, chat, change }),
  /** Cria um grupo (R54): participantes como JID ou `+número`. */
  waGroupCreate: (id: string, name: string, members: string[]) =>
    invoke<WaGroupCreated>("wa_group_create", { id, name, members }),
  /** Adiciona, remove, promove, rebaixa, aprova ou recusa (R56, R58); devolve quem falhou. */
  waGroupMembers: (id: string, chat: string, action: WaMemberAction, members: string[]) =>
    invoke<WaMemberFailure[]>("wa_group_members", { id, chat, action, members }),
  /** Link de convite (R57); `reset` troca o código. */
  waGroupInvite: (id: string, chat: string, reset: boolean) => invoke<string>("wa_group_invite", { id, chat, reset }),
  /** Pedidos para entrar (R58). */
  waGroupRequests: (id: string, chat: string) => invoke<WaJoinRequest[]>("wa_group_requests", { id, chat }),
  /** Prévia do grupo pelo link (`confirm` falso) ou entrar nele (R57). */
  waGroupJoin: (id: string, link: string, confirm: boolean) =>
    invoke<WaJoinResult>("wa_group_join", { id, link, confirm }),
  /** Status dos contatos e os meus (R60, R62). */
  waStatuses: (id: string) => invoke<WaStatusFeed>("wa_statuses", { id }),
  /** Vi um status (R60): avisa quem postou. */
  waStatusSeen: (id: string, author: string, status: string) =>
    invoke<void>("wa_status_seen", { id, author, status }),
  /** Foto ou vídeo de um status como `data:` (R60). */
  waStatusMedia: (id: string, status: string) => invoke<string>("wa_status_media", { id, status }),
  /** Para quem vai o próximo status (R61). */
  waStatusAudience: (id: string) => invoke<WaStatusAudience>("wa_status_audience", { id }),
  /** Publica um status (R61): foto e vídeo com os bytes e a miniatura JPEG. */
  waStatusPost: (id: string, post: WaStatusPost, media?: Uint8Array | null, thumb?: Uint8Array | null) => {
    const t = thumb ?? new Uint8Array();
    const m = media ?? new Uint8Array();
    const data = new Uint8Array(t.length + m.length);
    data.set(t, 0);
    data.set(m, t.length);
    return invoke<WaStatusItem>("wa_status_post", packUpload({ id, post, thumb: t.length }, data));
  },
  /** Apaga um status meu publicado pelo Papeo (R62). */
  waStatusDelete: (id: string, status: string) => invoke<void>("wa_status_delete", { id, status }),
  /** Canais que sigo (R63). */
  waChannels: (id: string) => invoke<WaChannel[]>("wa_channels", { id }),
  /** Publicações do canal, as 30 antes de `before` (`serverId`) ou as mais novas. */
  waChannelMessages: (id: string, channel: string, before?: number | null) =>
    invoke<WaChannelPost[]>("wa_channel_messages", { id, channel, before: before ?? null }),
  /** Canal aberto (`on`, recebe novidades ao vivo) ou fechado na tela; fechar só vale para esse canal. */
  waChannelWatch: (id: string, channel: string, on: boolean) => invoke<void>("wa_channel_watch", { id, channel, on }),
  /** Reagir, votar, seguir, deixar de seguir ou silenciar (R64, R65). */
  waChannelAct: (id: string, channel: string, action: WaChannelAction) =>
    invoke<void>("wa_channel_act", { id, channel, action }),
  /** Prévia do canal pelo link (R65). */
  waChannelPreview: (id: string, link: string) => invoke<WaChannelPreview>("wa_channel_preview", { id, link }),
  /** Foto ou vídeo de uma publicação de canal como `data:` (R63). */
  waChannelMedia: (id: string, channel: string, serverId: number) =>
    invoke<string>("wa_channel_media", { id, channel, serverId }),
  /** Foto do canal como `data:`, ou nada (R63). */
  waChannelPicture: (id: string, channel: string) => invoke<string | null>("wa_channel_picture", { id, channel }),
  /** Comunidades de que participo (R66). */
  waCommunities: (id: string) => invoke<WaCommunity[]>("wa_communities", { id }),
  /** Grupos de uma comunidade (R66). */
  waCommunityGroups: (id: string, community: string) =>
    invoke<WaCommunityGroup[]>("wa_community_groups", { id, community }),
  /** Entra num grupo da comunidade (R66): a conversa, ou nada se ficou esperando aprovação. */
  waCommunityJoin: (id: string, community: string, group: string) =>
    invoke<string | null>("wa_community_join", { id, community, group }),
  // Chamadas (spec 53). O som da outra pessoa chega por `speaker` em bytes
  // (`i16` little-endian, 16 kHz, mono); o microfone vai por `waCallMic`.
  waCalls: () => invoke<WaCalls>("wa_calls"),
  waCallAccept: (id: string, call: string, speaker: Channel<ArrayBuffer>) =>
    invoke<WaLiveCall>("wa_call_accept", { id, call, speaker }),
  waCallStart: (id: string, chat: string, speaker: Channel<ArrayBuffer>) =>
    invoke<WaLiveCall>("wa_call_start", { id, chat, speaker }),
  waCallReject: (id: string, call: string) => invoke<void>("wa_call_reject", { id, call }),
  waCallEnd: () => invoke<void>("wa_call_end"),
  waCallMute: (muted: boolean) => invoke<void>("wa_call_mute", { muted }),
  waCallMic: (frames: Uint8Array) => invoke<void>("wa_call_mic", frames),
  /** Mídia de uma mensagem: `view` abre (ou salva, sem visualização; devolve
   * o caminho salvo ou ""), `save` salva em Downloads, `data` devolve `data:`. */
  waMediaBytes: (id: string, chat: string, msg: string) =>
    invoke<ArrayBuffer>("wa_media", { id, chat, msg, mode: "binary" }),
  waMedia: (id: string, chat: string, msg: string, mode: "view" | "save" | "data") =>
    invoke<string>("wa_media", { id, chat, msg, mode }),
  waUpload: (id: string, chat: string, path: string, caption?: string | null, quote?: string | null) =>
    invoke<WaMsg>("wa_upload", { id, chat, path, caption: caption ?? null, quote: quote ?? null }),
  /** Reage (`emoji` vazio tira a reação). */
  waReact: (id: string, chat: string, msg: string, emoji: string) => invoke<WaMsg>("wa_react", { id, chat, msg, emoji }),
  waAvatar: (id: string, chat: string) => invoke<string | null>("wa_avatar", { id, chat }),
  /** Organizar (arquivar, fixar, trancar, lida, silenciar, apagar, limpar) e lembrar depois. */
  waChatAction: (id: string, chat: string, action: WaChatAction) => invoke<void>("wa_chat_action", { id, chat, action }),
  /** Editar, apagar (para todos ou para mim) e favoritar; `null` quando a mensagem saiu. */
  waMsgAction: (id: string, chat: string, msg: string, action: WaMsgAction) =>
    invoke<WaMsg | null>("wa_msg_action", { id, chat, msg, action }),
  /** Etiquetas da conta, das postas por último para as primeiras (spec 57). */
  waLabels: (id: string) => invoke<WaLabel[]>("wa_labels", { id }),
  /** Põe ou muda a etiqueta da mensagem (a data é a da primeira vez). */
  waLabelSet: (id: string, chat: string, msg: string, name: string, note: string) =>
    invoke<WaLabel>("wa_label_set", { id, chat, msg, name, note }),
  waLabelRemove: (id: string, chat: string, msg: string) => invoke<void>("wa_label_remove", { id, chat, msg }),
  /** A mensagem etiquetada ainda está guardada na conversa (senão, vale a cópia). */
  waLabelStored: (id: string, chat: string, msg: string) => invoke<boolean>("wa_label_stored", { id, chat, msg }),
  /** A cópia do áudio da mensagem etiquetada, em `data:`. */
  waLabelAudio: (id: string, chat: string, msg: string) => invoke<string>("wa_label_audio", { id, chat, msg }),
  /** Transcreve neste computador o áudio da mensagem (spec 58); devolve o texto. */
  waTranscribe: (id: string, chat: string, msg: string) => invoke<string>("wa_transcribe", { id, chat, msg }),
  waTranscribeCancel: () => invoke<void>("wa_transcribe_cancel"),
  /** Modelos de transcrição: o instalado e o download (spec 58). */
  speechState: () => invoke<SpeechState>("speech_state"),
  speechDownload: (model: string) => invoke<void>("speech_download", { model }),
  /** Cancela o download em andamento ou descarta o que parou no meio. */
  speechDownloadCancel: () => invoke<void>("speech_download_cancel"),
  speechRemove: () => invoke<void>("speech_remove"),
  /** Encaminha para 1 a 5 conversas; devolve quantas receberam. */
  waForward: (id: string, chat: string, msg: string, to: string[]) => invoke<number>("wa_forward", { id, chat, msg, to }),
  /** Conversa nova pelo número; devolve o endereço dela. */
  waNewChat: (id: string, phone: string) => invoke<string>("wa_new_chat", { id, phone }),
  waLocked: (id: string) => invoke<WaLocked>("wa_locked", { id }),
  /** Abre "Trancadas" (PIN do Papeo ou autenticação do sistema) ou fecha. */
  waLockedOpen: (id: string, open: boolean, pin?: string | null) =>
    invoke<void>("wa_locked_open", { id, open, pin: pin ?? null }),
  // ---- Leitor do Nextcloud Talk (spec 29)
  /** Abre a aprovação no navegador; o resultado chega por `onTalkLogin`. */
  talkLogin: (id: string) => invoke<void>("talk_login", { id }),
  talkLoginCancel: (id: string) => invoke<void>("talk_login_cancel", { id }),
  talkLogout: (id: string) => invoke<Snapshot>("talk_logout", { id }),
  talkRooms: (s: ServiceView, recent = false) => invoke<TalkRoom[]>("talk_rooms", { scope: scopeOf(s), generation: s.talkGeneration, recent }),
  talkMessages: (s: ServiceView, token: string, before?: number) =>
    invoke<TalkChunk>("talk_messages", { scope: scopeOf(s), generation: s.talkGeneration, token, before: before ?? null }),
  /** Espera (até 30 s) mensagens depois de `after`. */
  talkWait: (id: string, token: string, after: number) => invoke<TalkChunk>("talk_wait", { id, token, after }),
  talkSend: (id: string, token: string, text: string, replyTo?: number | null) =>
    invoke<TalkMessage | null>("talk_send", { id, token, text, replyTo: replyTo ?? null }),
  talkRead: (id: string, token: string, last: number) => invoke<void>("talk_read", { id, token, last }),
  talkChange: (s: ServiceView, room: string, m: TalkMessage,
    action: {kind:"inspect"|"delete"} | {kind:"edit"; text:string}) =>
    invoke<{ edit: boolean; delete: boolean }>("talk_change", {
      scope: scopeOf(s), generation: s.talkGeneration, change: {room, id:m.id, original:m.text, action},
    }),
  talkReact: (id: string, token: string, message: number, emoji: string, on: boolean) =>
    invoke<void>("talk_react", { id, token, message, emoji, on }),
  talkMentions: (id: string, token: string, search: string) =>
    invoke<TalkMention[]>("talk_mentions", { id, token, search }),
  talkAvatar: (id: string, token: string, version: string) =>
    invoke<string | null>("talk_avatar", { id, token, version }),
  talkPreview: (id: string, file: string) => invoke<string | null>("talk_preview", { id, file }),
  /** `open`: visualização (ou salva se não der); devolve o caminho salvo ou "". */
  talkFile: (id: string, path: string, name: string, open: boolean) =>
    invoke<string>("talk_file", { id, path, name, open }),
  /** Transcreve neste computador um arquivo de áudio de uma mensagem (spec
   * 59). `ticket` é o número que a janela dá ao pedido: vem no andamento
   * (`onTranscribe`) e é com ele que se cancela (`transcribeCancel`). */
  talkTranscribe: (id: string, path: string, ticket: number) => invoke<string>("talk_transcribe", { id, path, ticket }),
  /** Etiquetas em mensagens (spec 60): os três devolvem a lista inteira,
   *  das postas por último para as primeiras. */
  talkLabels: (id: string) => invoke<TalkLabel[]>("talk_labels", { id }),
  talkLabelSet: (id: string, room: string, roomName: string, name: string, note: string, msg: TalkKept) =>
    invoke<TalkLabel[]>("talk_label_set", { id, room, roomName, name, note, msg }),
  talkLabelRemove: (id: string, room: string, msg: number) => invoke<TalkLabel[]>("talk_label_remove", { id, room, msg }),
  /** Cancela o pedido `ticket` desta janela, em andamento ou por começar. */
  transcribeCancel: (ticket: number) => invoke<void>("transcribe_cancel", { ticket }),
  talkUpload: (id: string, token: string, path: string) => invoke<void>("talk_upload", { id, token, path }),
  /** Envia bytes colados ou arrastados para a conversa (spec 29, R18). */
  talkUploadBytes: (id: string, token: string, name: string, data: Uint8Array) =>
    invoke<void>("talk_upload_bytes", packUpload({ id, token, name }, data)),
  // Arquivos do Nextcloud (spec 51).
  cloudAccounts: () => invoke<CloudAccount[]>("cloud_accounts"),
  /** Conecta só os arquivos (o Talk segue pelo site); resultado em `onTalkLogin`. */
  cloudLogin: (id: string) => invoke<void>("cloud_login", { id }),
  cloudLoginCancel: (id: string) => invoke<void>("cloud_login_cancel", { id }),
  cloudLogout: (id: string) => invoke<void>("cloud_logout", { id }),
  cloudList: (id: string, path: string) => invoke<CloudListing>("cloud_list", { id, path }),
  cloudFavorites: (id: string) => invoke<CloudEntry[]>("cloud_favorites", { id }),
  cloudShared: (id: string) => invoke<CloudEntry[]>("cloud_shared", { id }),
  cloudSearch: (id: string, query: string) => invoke<CloudEntry[]>("cloud_search", { id, query }),
  cloudThumb: (id: string, file: string) => invoke<string | null>("cloud_thumb", { id, file }),
  cloudOpen: (id: string, path: string) => invoke<CloudOpened>("cloud_open", { id, path }),
  /** Baixa para Downloads; devolve o caminho salvo. */
  cloudDownload: (id: string, path: string) => invoke<string>("cloud_download", { id, path }),
  cloudReveal: (id: string, path: string) => invoke<void>("cloud_reveal", { id, path }),
  /** Arquivos do computador escolhidos para enviar (diálogo aberto pelo backend). */
  cloudPick: () => invoke<string[]>("cloud_pick"),
  /** Envia `path` (local) para `folder`; progresso em `onCloudTransfer`. */
  cloudUpload: (
    id: string,
    transfer: string,
    folder: string,
    path: string,
    conflict: CloudConflict,
    etag?: string | null,
  ) => invoke<CloudUploaded>("cloud_upload", { id, transfer, folder, path, conflict, etag: etag ?? null }),
  cloudTransferCancel: (transfer: string) => invoke<void>("cloud_transfer_cancel", { transfer }),
  cloudMkdir: (id: string, folder: string, name: string) => invoke<string>("cloud_mkdir", { id, folder, name }),
  /** Renomeia, move ou copia (`copy`) sem sobrescrever; devolve o novo caminho. */
  cloudMove: (id: string, path: string, folder: string, name: string, copy: boolean) =>
    invoke<string>("cloud_move", { id, path, folder, name, copy }),
  /** Exclui (vai para a lixeira do Nextcloud). */
  cloudDelete: (id: string, path: string) => invoke<void>("cloud_delete", { id, path }),
  /** Baixa uma cópia de trabalho e abre no editor do Papeo (salvar envia de volta). */
  cloudEdit: (id: string, path: string) => invoke<void>("cloud_edit", { id, path }),
  /** Na janela do editor: é uma cópia do Nextcloud? Conta, pasta e estado do envio. */
  cloudWorkInfo: () => invoke<CloudWorkInfo | null>("cloud_work_info"),
  cloudWorkRetry: () => invoke<void>("cloud_work_retry"),
  /** Mudou no servidor: envia como cópia com outro nome na mesma pasta. */
  cloudWorkCopy: () => invoke<void>("cloud_work_copy"),
  /** Fecha a janela sem enviar a última gravação. */
  cloudWorkDiscard: () => invoke<void>("cloud_work_discard"),
  cloudWorkStay: () => invoke<void>("cloud_work_stay"),
  /** Regras do servidor para links públicos (senha e validade obrigatórias). */
  cloudSharePolicy: (id: string) => invoke<CloudSharePolicy>("cloud_share_policy", { id }),
  cloudShareList: (id: string, path: string) => invoke<CloudShare[]>("cloud_share_list", { id, path }),
  /** `expire` em `AAAA-MM-DD`; `edit` também deixa enviar e editar. */
  cloudShareCreate: (id: string, path: string, password: string | null, expire: string | null, edit: boolean) =>
    invoke<CloudShare>("cloud_share_create", { id, path, password, expire, edit }),
  cloudShareDelete: (id: string, share: string) => invoke<void>("cloud_share_delete", { id, share }),
  /** Compartilha o arquivo da nuvem na conversa `token` do Talk. */
  cloudShareRoom: (id: string, path: string, token: string) => invoke<void>("cloud_share_room", { id, path, token }),
  /** Cópia para anexar ao e-mail, até `max` bytes. */
  cloudAttach: (id: string, path: string, max: number) =>
    invoke<{ name: string; mime: string; data: string }>("cloud_attach", { id, path, max }),
  setNotifications: (id: string, enabled: boolean) =>
    invoke<Snapshot>("set_notifications", { id, enabled }),
  muteService: (id: string, minutes: number) => invoke<Snapshot>("mute_service", { id, minutes }),
  setMediaPolicy: (id: string, policy: MediaPolicy) =>
    invoke<Snapshot>("set_media_policy", { id, policy }),
  setZoom: (id: string, change: { zoom?: number; delta?: number }) =>
    invoke<Snapshot>("set_zoom", { id, zoom: change.zoom ?? null, delta: change.delta ?? null }),
  activate: (id: string | null) => invoke<Snapshot>("activate_service", { id }),
  hibernate: (id: string) => invoke<Snapshot>("hibernate_service", { id }),
  centralOpenChat: (service: ServiceView, origin: Origin) =>
    invoke<Snapshot>("central_open_chat",{scope:scopeOf(service),origin}),
  centralWorkspace: (services: ServiceView[], vertical: boolean) =>
    invoke<Snapshot>("central_workspace",{scopes:services.map(scopeOf),vertical}),
  centralReview: (service: ServiceView) => invoke<MailReview>("central_review",{scope:scopeOf(service)}),
  centralWaSearch: (service: ServiceView, query: string, skip: number) =>
    invoke<{results:[WaChat,WaFound[]][]; next:number|null}>("central_wa_search",{scope:scopeOf(service),query,skip}),
  localAssist: (service:ServiceView, origin:Origin, ticket:string, request:import("./communication/assist").Ask) =>
    invoke<import("./communication/assist").Result>("local_assist",{scope:scopeOf(service),origin,ticket,request}),
  centralDeadlines: (service:ServiceView) => invoke<number[]>("central_deadlines",{scope:scopeOf(service)}),
  centralList: (service: ServiceView) => invoke<CentralItem[]>("central_list", { scope: scopeOf(service) }),
  centralChange: (service: ServiceView, item: CentralItem, remove = false) =>
    invoke<CentralItem[]>("central_change", { scope: scopeOf(service), item, remove }),
  socialOpen: (id: string, session: string, external: boolean, channel?: string) =>
    invoke<void>("social_open", { id, session, channel, external }),
  /** `exact`: nome inteiro da conversa; senão, abre se houver um só resultado. */
  openChat: (id: string, query: string, exact: boolean) =>
    invoke<Snapshot>("open_chat", { id, query, exact }),
  /** Resposta rápida: o site envia sem o app vir para frente. */
  sendReply: (id: string, chat: string, text: string, open?: string) =>
    invoke<Snapshot>("send_reply", { id, chat, text, open: open ?? null }),
  /** Mini janela → app: mostra a janela e, se pedido, a conta/conversa. */
  showApp: (id: string | null = null, chat: string | null = null) =>
    invoke<Snapshot>("show_app", { id, chat }),
  hidePopover: () => invoke<void>("hide_popover"),
  reload: (id: string) => invoke<void>("reload_service", { id }),
  setContentArea: (area: Area) => invoke<void>("set_content_area", { area }),
  setOverlay: (open: boolean) => invoke<void>("set_overlay", { open }),
  /** Tela dividida: `id` à direita da conta aberta (spec 30). */
  /** Conta em janela separada (spec 32). */
  detachService: (id: string) => invoke<Snapshot>("detach_service", { id }),
  /** `configure`: a principal abre a configuração do e-mail da conta. */
  attachService: (id: string, configure = false) =>
    invoke<Snapshot>("attach_service", { id, configure }),
  /** `left`: `id` fica à esquerda (sem valor: à direita). */
  splitOpen: (id: string, ratio: number, left = false) => invoke<Snapshot>("split_open", { id, ratio, left }),
  splitClose: () => invoke<Snapshot>("split_close"),
  splitRatio: (ratio: number) => invoke<void>("split_ratio", { ratio }),
  /** Põe a conta num lado (ou no painel `pane`); `ratios`: as guardadas para a combinação. */
  splitPlace: (id: string, side: SplitSide, ratios?: number[], pane?: number) =>
    invoke<Snapshot>("split_place", { id, side, ratios: ratios ?? null, pane: pane ?? null }),
  splitDir: (dir: SplitDir, ratios?: number[]) => invoke<Snapshot>("split_dir", { dir, ratios: ratios ?? null }),
  splitRatios: (ratios: number[]) => invoke<void>("split_ratios", { ratios }),
  /** `null` desliga; 0 = até reativar; n = por n minutos. */
  setDnd: (minutes: number | null) => invoke<Snapshot>("set_dnd", { minutes }),
  setQuietHours: (quietHours: QuietHours) => invoke<Snapshot>("set_quiet_hours", { quietHours }),
  /** Troca rápida; no automático, vale até o expediente mudar. */
  setMode: (mode: Mode) => invoke<Snapshot>("set_mode", { mode }),
  setModeSchedule: (mode: ModeChoice, workHours: WorkHours) =>
    invoke<Snapshot>("set_mode_schedule", { mode, workHours }),
  setPreferences: (
    prefs: Partial<
      Pick<
        Settings,
        | "closeToTray"
        | "startHidden"
        | "openOnNotificationFocus"
        | "notificationPreview"
        | "protectScreen"
        | "reloadAboveMb"
        | "memoryProfile"
        | "memoryBudgetMb"
        | "openLinks"
        | "attachments"
        | "voiceCapture"
        | "sleepOutsideMode"
        | "accountFrame"
        | "diagnostics"
        | "mailUndoSecs"
        | "mailCompose"
        | "mailThreads"
        | "mailOffline"
        | "mailOfflineQuota"
        | "silenceSummary"
        | "usageTracking"
        | "mailGlobalSearch"
        | "homeOrder"
        | "homeHidden"
        | "language"
        | "annotationAuthor"
      >
    >,
  ) => invoke<Snapshot>("set_preferences", { prefs }),
  dismissSilenceSummary: () => invoke<Snapshot>("dismiss_silence_summary"),
  setQuickReplies: (replies: QuickReply[]) => invoke<Snapshot>("set_quick_replies", { replies }),
  setAutostart: (enabled: boolean) => invoke<Snapshot>("set_autostart", { enabled }),
  setDownloadsDir: (path: string | null) => invoke<Snapshot>("set_downloads_dir", { path }),
  revealDownload: (id: number) => invoke<void>("reveal_download", { id }),
  openDownloadsDir: () => invoke<void>("open_downloads_dir"),
  clearDownloads: () => invoke<Snapshot>("clear_downloads"),
  /** Documentos recentes (spec 35 R30): só neste computador. */
  recentDocs: () => invoke<RecentDoc[]>("docs_recent"),
  forgetDoc: (path: string) => invoke<void>("docs_forget", { path }),
  clearDocs: () => invoke<void>("docs_clear"),
  revealDoc: (path: string) => invoke<void>("docs_reveal", { path }),
  /** A tela Documentos abriu ou fechou: o backend põe por cima a camada que aceita soltar arquivos. */
  docsView: (open: boolean, theme: string) => invoke<void>("docs_view", { open, theme }),
  /** Camada da tela Documentos montada (só a camada `docs-*` chama). */
  docsReady: () => invoke<void>("docs_ready"),
  getMemory: () => invoke<MemoryReport>("get_memory"),
  getUsage: () => invoke<UsageView>("get_usage"),
  clearUsage: () => invoke<void>("clear_usage"),
  /** Relatório de diagnóstico para a pré-visualização (spec 48). */
  diagnosticReport: () => invoke<DiagnosticReport>("diagnostic_report"),
  /** Grava o texto mostrado num .txt escolhido no diálogo; `false` se cancelou. */
  diagnosticSave: (text: string) => invoke<boolean>("diagnostic_save", { text }),
  /** Abre no navegador padrão (plugin opener; só http/https). */
  openUrl: (url: string) => invoke<void>("plugin:opener|open_url", { url }),
  exportConfig: (path: string) => invoke<void>("export_config", { path }),
  /** Backup automático deste computador (spec 76). */
  autoBackupState: () => invoke<AutoBackup>("auto_backup_state"),
  /** Liga na pasta (e grava a primeira cópia) ou desliga (`null`). */
  autoBackupSet: (dir: string | null) => invoke<AutoBackup>("auto_backup_set", { dir }),
  autoBackupNow: () => invoke<AutoBackup>("auto_backup_now"),
  previewBackup: (path: string) =>
    invoke<{ services: string[]; tasks?: number | null; notes?: number | null }>("preview_backup", { path }),
  importConfig: (path: string) => invoke<Snapshot>("import_config", { path }),
  /** Sai da conta: troca a sessão e apaga cookies, cache e conversas guardadas. */
  clearServiceData: (id: string) => invoke<Snapshot>("clear_service_data", { id }),
  getOrphanSessions: () => invoke<number>("get_orphan_sessions"),
  cleanOrphanSessions: () => invoke<number>("clean_orphan_sessions"),
  setLock: (enabled: boolean, afterMinutes: number) =>
    invoke<Snapshot>("set_lock", { enabled, afterMinutes }),
  lockNow: () => invoke<Snapshot>("lock_now"),
  unlock: (pin?: string) => invoke<Snapshot>("unlock", { pin: pin ?? null }),
  /** Cria/troca (`pin`) ou remove (`pin` nulo) o PIN do Papeo; `current` = PIN atual. */
  setLockPin: (current: string | null, pin: string | null) =>
    invoke<Snapshot>("set_lock_pin", { current, pin }),
  /** "Esqueci o PIN": sai de todas as contas, apaga tarefas e desbloqueia. */
  forgetLockPin: () => invoke<Snapshot>("forget_lock_pin"),
  /** Windows: abre as opções de entrada (PIN do Windows Hello). */
  openSigninSettings: () => invoke<void>("open_signin_settings"),
  setAppearance: (appearance: Appearance) => invoke<Snapshot>("set_appearance", { appearance }),
  checkUpdate: () => invoke<Snapshot>("check_update"),
  /** Baixa, instala e reinicia o app. */
  installUpdate: () => invoke<Snapshot>("install_update"),
  /** Liga/desliga a verificação automática e marca o aviso como visto. */
  /** `auto` ausente mantém a escolha da instalação sozinha. */
  setUpdates: (check: boolean, auto?: boolean) => invoke<Snapshot>("set_updates", { check, auto: auto ?? null }),
  /** Esta janela tem (ou deixou de ter) algo por enviar (spec 10, R11). */
  setUpdateHold: (hold: boolean) => invoke<void>("set_update_hold", { hold }),
  getOrganizer: () => invoke<Organizer>("get_organizer"),
  /** Cria (`id` nulo) ou altera uma tarefa. */
  saveTask: (id: string | null, task: TaskFields) => invoke<Organizer>("save_task", { id, task }),
  /** `seen`: a vez que a pessoa viu (tarefa que repete não pula duas). */
  setTaskDone: (id: string, done: boolean, seen?: Pick<Task, "remindAt" | "due">) =>
    invoke<Organizer>("set_task_done", {
      id,
      done,
      seen: seen ? { remindAt: seen.remindAt ?? null, due: seen.due ?? null } : null,
    }),
  /** Adia o aviso para `until` (segundos Unix). */
  snoozeTask: (id: string, until: number) => invoke<Organizer>("snooze_task", { id, until }),
  deleteTask: (id: string) => invoke<Organizer>("delete_task", { id }),
  /** "Responder depois": lembrete ligado à conversa para `at` (segundos Unix). */
  replyLater: (serviceId: string, chat: string, at: number) =>
    invoke<Organizer>("reply_later", { serviceId, chat, at }),
  /** Mini janela: abre o app na conversa da tarefa (ou em Tarefas). */
  showTask: (id: string) => invoke<void>("show_task", { id }),
  /** Anotação de uma conversa (`link`) ou de um contato existente. */
  saveNote: (target: { link?: ChatLink; contactId?: string }, note: string) =>
    invoke<Organizer>("save_note", {
      link: target.link ?? null,
      contactId: target.contactId ?? null,
      note,
    }),
  /** Barra da prévia de links (só a webview `preview-bar` pode chamar). */
  previewState: () => invoke<PreviewInfo>("preview_state"),
  previewOpenBrowser: () => invoke<void>("preview_open_browser"),
  previewClose: () => invoke<void>("preview_close"),
  attachmentState: () => invoke<AttachmentInfo>("attachment_state"),
  attachmentSave: () => invoke<void>("attachment_save"),
  attachmentOpenApp: () => invoke<void>("attachment_open_app"),
  /** Planilha do anexo no editor do Papeo (spec 35 R2); erro como código (`sheetError`). */
  attachmentEdit: () => invoke<void>("attachment_edit"),
  /** PDF do anexo no leitor do Papeo (spec 36 R12); erro como código. */
  attachmentPdf: () => invoke<void>("attachment_pdf"),
  /** Documento do Word do anexo no editor do Papeo (spec 50 R19); erro como código. */
  attachmentWriter: () => invoke<void>("attachment_writer"),
  attachmentReveal: () => invoke<void>("attachment_reveal"),
  attachmentClose: () => invoke<void>("attachment_close"),
};

/** Sincronização pelo Google Drive. */
export interface SyncStatus {
  available: boolean;
  signedIn: boolean;
  connected: boolean;
  /** Falta a frase-senha: criar (primeiro computador) ou digitar. */
  needsPassphrase?: "create" | "enter" | null;
  running: boolean;
  /** Segundos Unix. */
  lastSync?: number | null;
  error?: string | null;
  deviceName: string;
  /** Outros computadores sincronizando. */
  devices: number;
}

export const syncApi = {
  syncStatus: () => invoke<SyncStatus>("sync_status"),
  /** Abre o navegador para entrar na conta Google. */
  syncConnect: () => invoke<SyncStatus>("sync_connect"),
  syncPassphrase: (passphrase: string) => invoke<SyncStatus>("sync_passphrase", { passphrase }),
  syncNow: () => invoke<SyncStatus>("sync_now"),
  /** Esqueceu a frase: apaga a nuvem e recomeça com outra. */
  syncReset: (passphrase: string) => invoke<SyncStatus>("sync_reset", { passphrase }),
  /** `forget`: apaga da nuvem a cópia deste computador. */
  syncDisconnect: (forget: boolean) => invoke<SyncStatus>("sync_disconnect", { forget }),
};

export interface PreviewInfo {
  url: string;
  title: string;
}

export function onPreview(cb: (p: PreviewInfo) => void): Promise<UnlistenFn> {
  return listen<PreviewInfo>("papeo://preview", (e) => cb(e.payload));
}

/** Anexo aberto na visualização (`src-tauri/src/attachment.rs`). */
export interface AttachmentInfo {
  fileName: string;
  /** Sem valor: nada aberto. `external`: sem visualização aqui (Windows, Office). */
  view?: "quickLook" | "web" | "external" | null;
  saved: boolean;
  /** `.xlsx`: "Editar no Papeo". */
  editable?: boolean;
  /** `.pdf`: "Abrir no leitor do Papeo". */
  pdf?: boolean;
  /** `.docx`: "Editar no Papeo" (spec 50 R19). */
  document?: boolean;
}

export function onAttachment(cb: (a: AttachmentInfo) => void): Promise<UnlistenFn> {
  return listen<AttachmentInfo>("papeo://attachment", (e) => cb(e.payload));
}

export const ATTACHMENT_OPTIONS: { value: AttachmentMode; label: string }[] = [
  { value: "save", label: tk("Salvar na pasta") },
  { value: "preview", label: tk("Visualizar antes") },
];

export const LINK_OPTIONS: { value: LinkTarget; label: string }[] = [
  { value: "browser", label: tk("No navegador") },
  { value: "preview", label: tk("Na prévia do Papeo") },
];

export type MailRole = "inbox" | "drafts" | "sent" | "archive" | "all" | "flagged" | "junk" | "trash";

export interface MailFolder {
  /** Nome no servidor (vai de volta nos comandos). */
  path: string;
  name: string;
  depth: number;
  role?: MailRole | null;
  /** Não lidas (spec 40); ausente enquanto o servidor não disse. */
  unseen?: number | null;
}

/** O que "Esvaziar" vai apagar (spec 73). */
export interface MailEmptying {
  count: number;
  last: number;
  validity: MailValidity;
}

export interface MailAddr {
  name: string;
  email: string;
}

export interface MailSummary {
  uid: number;
  from: MailAddr;
  to: MailAddr[];
  subject: string;
  /** Segundos Unix. */
  date: number;
  seen: boolean;
  flagged: boolean;
  answered: boolean;
  size: number;
  preview: string;
  hasAttachments: boolean;
  /** Cabeçalhos de conversa (spec 40): só com "Agrupar em conversas". */
  messageId?: string;
  /** Ausente em listas anteriores à captura dos participantes em cópia. */
  cc?: MailAddr[];
  /** Múltiplos autores ou destinatários que o resumo não representa por inteiro. */
  incompleteParticipants?: boolean;
  inReplyTo?: string;
  references?: string[];
  /** `X-GM-THRID` do Gmail. */
  thread?: string | null;
  automated?: boolean;
}

/** UIDVALIDITY da pasta quando a lista foi lida (RFC 9051 §2.3.1.1): a
 * geração dos UIDs. `null`: lista guardada antes deste campo, ou servidor
 * que não informa. */
export type MailValidity = number | null;

export interface MailPage {
  messages: MailSummary[];
  total: number;
  validity?: MailValidity;
}

/** Busca global de uma conta (spec 47). `state` diz por que não buscou. */
export interface MailGlobalSearch {
  state: "ok" | "connecting" | "offline" | "auth" | "noPassword" | "off" | "noReader" | "busy";
  hits: { folder: string; role: "inbox" | "sent"; validity: MailValidity; message: MailSummary }[];
}

export interface MailCache {
  folders: MailFolder[];
  /** A pasta usada mais recentemente primeiro. */
  lists: { path: string; total: number; messages: MailSummary[]; validity?: MailValidity }[];
}

/** Marca do erro de ação vinda de uma lista de outra geração (a pasta mudou
 * no servidor): nada foi feito; a tela invalida e recarrega. */
const STALE_MARK = "papeo-stale:";
export function isStaleMail(err: unknown): boolean {
  return typeof err === "string" && err.startsWith(STALE_MARK);
}

/** Marca do erro do leitor por falta de conexão com o servidor (spec 42). */
const OFFLINE_MARK = "papeo-offline:";
export function isOfflineMail(err: unknown): boolean {
  return typeof err === "string" && err.startsWith(OFFLINE_MARK);
}

/** Resultado de mover/excluir: UIDs novos no destino (vazio se o servidor
 * não diz) e a geração do destino (para desfazer conferir). */
export interface MailMoved {
  uids: number[];
  validity: MailValidity;
}

/** Referência a uma mensagem de pasta (rascunho de outro programa). */
export interface MailRef {
  folder: string;
  uid: number;
  messageId?: string;
  validity?: MailValidity;
}

export interface MailAttachment {
  index: number;
  name: string;
  mime: string;
  size: number;
  /** Guardado para usar sem rede (spec 42, R26). */
  stored?: boolean;
}

/** Anexo da original para o editor do encaminhamento (spec 42): conteúdo
 * em base64 ou, indisponível, a razão. */
export interface MailForwardAttachment {
  index: number;
  name?: string | null;
  data?: string | null;
  missing?: string | null;
}

export interface MailMessage {
  invitation?: import("./mail/invitation").Invitation | null;
  uid: number;
  subject: string;
  from: MailAddr[];
  to: MailAddr[];
  cc: MailAddr[];
  replyTo: MailAddr[];
  date: number;
  messageId: string;
  references: string[];
  /** HTML já limpo pelo Papeo. */
  html?: string | null;
  /** O HTML pede imagens de fora (bloqueadas até mostrar). */
  hasRemote: boolean;
  text: string;
  attachments: MailAttachment[];
  seen: boolean;
  flagged: boolean;
  /** Sair da lista (`https:` ou `mailto:`), se o e-mail oferece. */
  unsubscribe?: string | null;
  /** Quem mandou pede confirmação de leitura, ainda não respondida: o
   * endereço para onde ela iria (spec 56). */
  receiptTo?: string | null;
  /** Relatório de entrega (spec 61): o que o servidor informou, por
   * destinatário. Ausente quando a mensagem não é um relatório. */
  delivery?: MailDeliveryLine[];
  /** Cópia guardada, mostrada sem rede (spec 42, R7). */
  offline?: boolean;
  /** Quando a cópia foi guardada (segundos Unix). */
  savedAt?: number | null;
}

/** O que a janela de uma mensagem recebe do leitor (spec 55). */
export interface MailViewOpening {
  owner: AccountScope;
  /** Conta (posta pelo backend). */
  id: string;
  folder: string;
  /** Geração da lista de onde a mensagem foi aberta (anexos, resposta). */
  gen: MailValidity;
  message: MailMessage;
  showImages: boolean;
  /** Abrir já imprimindo. */
  print: boolean;
}

/** UIDs guardados para ler sem rede de uma pasta, numa geração (spec 42). */
export interface MailStoredUids {
  folder: string;
  validity: number;
  uids: number[];
}

/** Mensagens e bytes guardados de uma conta (spec 42, R20). */
export interface MailOfflineUsage {
  id: string;
  messages: number;
  bytes: number;
  /** Chegou ao teto de 10.000 mensagens (spec 49, R4). */
  full: boolean;
}

/** Uso por conta e espaço livre no disco (spec 49, R13 e R14). */
export interface MailOfflineReport {
  accounts: MailOfflineUsage[];
  diskFree: number | null;
}

/** O que uma cota nova tira de uma conta (spec 49, R7). */
export interface MailOfflineFreed {
  id: string;
  messages: number;
  bytes: number;
}

/** Um passo do adiantamento (spec 49, R8); `next: null`: parou. */
export interface MailPrefetchStep {
  saved: number;
  next: number | null;
}

/** Espaço do e-mail sem rede (spec 49). */
export interface MailOfflineQuota {
  mode: "total" | "perAccount";
  /** Cota do modo total, em MB. */
  totalMb: number;
  /** Cota de cada conta (id → MB) no modo por conta. */
  accounts: Record<string, number>;
}

/** Cotas que a pessoa pode escolher, em MB (spec 49, R2). */
export const OFFLINE_QUOTA_MB = [100, 200, 500, 1024, 2048, 5120, 10240] as const;
export const DEFAULT_OFFLINE_QUOTA_MB = 200;

/** O valor da lista mais próximo abaixo de `mb` (como o núcleo). */
export function snapQuota(mb: number): number {
  return [...OFFLINE_QUOTA_MB].reverse().find((c) => c <= mb) ?? OFFLINE_QUOTA_MB[0];
}

/** Cota inicial do modo total: a menor da lista em que caiba `sumMb`. */
export function totalQuotaFor(sumMb: number): number {
  return OFFLINE_QUOTA_MB.find((c) => c >= sumMb) ?? OFFLINE_QUOTA_MB[OFFLINE_QUOTA_MB.length - 1];
}

/** Cota de uma conta no modo por conta, em MB. */
export function accountQuota(q: MailOfflineQuota, id: string): number {
  return snapQuota(q.accounts[id] ?? DEFAULT_OFFLINE_QUOTA_MB);
}

export type MailFilter = "all" | "unread" | "flagged" | "attachments";

export interface MailDraft {
  owner?:AccountScope|null;
  /** Outro endereço da pessoa por onde enviar (spec 67); vazio: o principal. */
  from?: string | null;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  body: string;
  /** Texto com formatação (spec 31): HTML do editor com o marcador da
   * assinatura; `null` = só o texto. */
  bodyHtml?: string | null;
  inReplyTo?: string | null;
  references?: string[];
  replyFolder?: string | null;
  replyUid?: number | null;
  /** Geração da pasta da original (a marca de respondida confere). */
  replyValidity?: MailValidity;
  /** Conteúdo em base64. */
  attachments: { name: string; mime: string; data: string }[];
  /** Rascunho no servidor (spec 18). */
  draftToken?: string | null;
  replaces?: MailRef | null;
  /** Pede confirmação de leitura a quem receber (spec 56). */
  receipt?: boolean;
  /** Pede ao servidor a confirmação de entrega (spec 61). */
  delivery?: boolean;
  /** Cria a pendência se ninguém responder em tantos dias (spec 65). */
  remindDays?: number | null;
}

/** Uma linha do relatório de entrega (spec 61). É dado de fora: mostrado
 * como texto, como "o que o servidor informou". */
export interface MailDeliveryLine {
  recipient: string;
  action: "delivered" | "relayed" | "expanded" | "delayed" | "failed";
  /** Código do servidor (`5.1.1`), se veio. */
  status: string;
  /** O motivo que o servidor deu, se veio. */
  detail: string;
}

/** Rascunho da pasta Rascunhos aberto para continuar no editor. */
export interface MailOpenedDraft {
  from?: string | null;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  body: string;
  bodyHtml: string | null;
  inReplyTo: string | null;
  references: string[];
  attachments: { name: string; mime: string; data: string }[];
  draftToken: string | null;
  replaces: MailRef | null;
  receipt?: boolean;
  delivery?: boolean;
  remindDays?: number | null;
}

export interface MailHold {
  holdId: string;
  secs: number;
}

/** Envio ainda na espera (do backend, valendo em qualquer janela). */
export interface MailReview {
  waiting: MailWaiting[];
  scheduled: MailScheduled[];
  returned: {holdId:string;subject:string;maybeSent:boolean;failed:boolean}[];
}

export interface MailWaiting {
  holdId: string;
  subject: string;
  /** Quanto falta para sair (ms). */
  leftMs: number;
}

/** E-mail guardado que ainda não voltou ao editor. */
export interface MailUnsent {
  holdId: string;
  draft: MailDraft;
  /** O app fechou durante o envio: pode ter saído. */
  maybeSent: boolean;
  /** O envio falhou com este erro. */
  error: string | null;
}

/** Fim de um envio em espera: sem `error`, enviado; com erro, o e-mail volta. */
export interface MailSendOutcome {
  holdId: string;
  id: string;
  error: string | null;
  draft: MailDraft | null;
  /** O servidor já tinha o e-mail e não respondeu: pode ter saído. */
  maybeSent: boolean;
}

export function onMailSend(cb: (o: MailSendOutcome) => void): Promise<UnlistenFn> {
  return listen<MailSendOutcome>("papeo://mail-send", (e) => cb(e.payload));
}

/** A espera de envios da conta mudou (em qualquer janela): reler. */
/** Situação de um e-mail agendado (spec 41). */
export type MailScheduledState = "waiting" | "sending" | "late" | "maybeSent" | "failed" | "accountChanged";

export interface MailScheduled {
  schedId: string;
  subject: string;
  to: string[];
  /** Segundos Unix. */
  at: number;
  state: MailScheduledState;
  error?: string | null;
}

/** A fila de agendados da conta mudou (spec 41). */
export function onMailScheduled(cb: (id: string) => void): Promise<UnlistenFn> {
  return listen<{ id: string }>("papeo://mail-scheduled", (e) => cb(e.payload.id));
}

export function onCentralChange(cb: (id: string) => void): Promise<UnlistenFn> {
  return listen<string>("papeo://central-changed", (e) => cb(e.payload));
}

/** As regras mudaram mensagens da conta `id` (spec 71). */
/** Uma cópia automática terminou, com ou sem erro (spec 76). */
export function onAutoBackup(cb: () => void): Promise<UnlistenFn> {
  return listen("papeo://auto-backup-changed", () => cb());
}
export function onMailRules(cb: (id: string) => void): Promise<UnlistenFn> {
  return listen<string>("papeo://mail-rules", (e) => cb(e.payload));
}

export function onMailOutbox(cb: (id: string) => void): Promise<UnlistenFn> {
  return listen<{ id: string }>("papeo://mail-outbox", (e) => cb(e.payload.id));
}

/** Clique num aviso de e-mail de conta com o leitor: procura o assunto. */
/** `uid`: a mensagem na Caixa de Entrada (aviso de e-mail novo), se conhecida;
 * `validity`: a geração (UIDVALIDITY) da caixa em que o vigia a viu. */
export function onMailReveal(
  cb: (r: { id: string; query: string; uid?: number | null; validity?: number | null; folder?: string | null; owner?: AccountScope | null }) => void,
): Promise<UnlistenFn> {
  return listen<{ id: string; query: string; uid?: number | null; validity?: number | null; folder?: string | null; owner?: AccountScope | null }>("papeo://mail-reveal", (e) => cb(e.payload));
}

/** Arquivo ou pasta do Nextcloud (spec 51); `path` relativo à pasta da pessoa. */
export interface CloudEntry {
  path: string;
  name: string;
  dir: boolean;
  size: number;
  /** Segundos Unix (0 = desconhecida). */
  modified: number;
  etag: string;
  fileId: string;
  mime: string;
  favorite: boolean;
  shared: boolean;
  hasPreview: boolean;
  encrypted: boolean;
}

export interface CloudListing {
  path: string;
  entries: CloudEntry[];
  /** Pasta sincronizada pelo app oficial do Nextcloud neste computador. */
  synced: boolean;
  /** Mais itens do que o Papeo lista (o resto só no site). */
  truncated: boolean;
}

export interface CloudAccount {
  id: string;
  name: string;
  connected: boolean;
  /** Conectada só para os arquivos (o Talk segue pelo site). */
  site: boolean;
}

/** Link público de um arquivo ou pasta do Nextcloud (spec 51, R25). */
export interface CloudShare {
  id: string;
  url: string;
  expiration?: string | null;
  password: boolean;
  edit: boolean;
}

export interface CloudSharePolicy {
  enabled: boolean;
  passwordRequired: boolean;
  expireRequired: boolean;
  expireDays?: number | null;
}

/** Cópia de trabalho de um arquivo do Nextcloud aberta num editor (spec 51, etapa 3). */
export interface CloudWorkInfo {
  account: string;
  folder: string;
  name: string;
  state: "saved" | "sending" | "failed" | "conflict";
  error?: string | null;
}

/** O estado do envio de alguma cópia de trabalho mudou. */
export function onCloudSaved(cb: () => void): Promise<UnlistenFn> {
  return listen("papeo://cloud-saved", () => cb());
}

/** A janela pediu para fechar com uma gravação que não chegou ao Nextcloud. */
export function onCloudUnsent(cb: () => void): Promise<UnlistenFn> {
  return listen("papeo://cloud-unsent", () => cb());
}

/** Com nome repetido: perguntar, substituir a versão vista ou manter os dois. */
export type CloudConflict = "ask" | "replace" | "keep";

export type CloudUploaded = { status: "done"; path: string } | { status: "exists"; name: string; etag: string };

/** Progresso de um envio ao Nextcloud. */
export function onCloudTransfer(cb: (p: { transfer: string; sent: number; total: number }) => void): Promise<UnlistenFn> {
  return listen<{ transfer: string; sent: number; total: number }>("papeo://cloud-transfer", (e) => cb(e.payload));
}

/** Como o arquivo abriu: local (app oficial), na visualização ou salvo em Downloads. */
export type CloudOpened = { how: "local" } | { how: "viewer" } | { how: "saved"; path: string };

export function onTalkLogin(cb: (r: { id: string; ok: boolean; error?: string | null }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; ok: boolean; error?: string | null }>("papeo://talk-login", (e) => cb(e.payload));
}

/** Lista de conversas trazida pelo vigia do Talk (a cada 30–60 s). */
export function onTalkRooms(cb: (r: { id: string; owner: AccountScope; generation: number; rooms: TalkRoom[] }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; owner: AccountScope; generation: number; rooms: TalkRoom[] }>("papeo://talk-rooms", (e) => cb(e.payload));
}

/** "Abrir do Nextcloud" em Documentos pediu a tela Arquivos (spec 51, R2). */
export function onShowFiles(cb: () => void): Promise<UnlistenFn> {
  return listen(SHOW_FILES, () => cb());
}

/** Avisa as telas Documentos que as contas Nextcloud mudaram. */
export function notifyCloudAccounts(): Promise<void> {
  return emit(CLOUD_ACCOUNTS);
}

export function onCloudAccounts(cb: () => void): Promise<UnlistenFn> {
  return listen(CLOUD_ACCOUNTS, () => cb());
}

/** Clique num aviso do Talk com o leitor: abre a conversa. */
export function onTalkReveal(cb: (r: { id: string; token: string; message?: number | null; owner?: AccountScope }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; token: string; message?: number | null; owner?: AccountScope }>("papeo://talk-reveal", (e) => cb(e.payload));
}

/** Situação da vinculação do WhatsApp no leitor (spec 52). */
export function onWaState(cb: (r: { id: string; link: WaLink }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; link: WaLink }>("papeo://wa-state", (e) => cb(e.payload));
}

/** A lista de conversas do WhatsApp mudou (pedir `waChats`). */
export function onWaChats(cb: (r: { id: string }) => void): Promise<UnlistenFn> {
  return listen<{ id: string }>("papeo://wa-chats", (e) => cb(e.payload));
}

/** Mensagem nova ou alterada (reação, edição, apagada) numa conversa. */
export function onWaMessage(cb: (r: { id: string; chat: string; msg: WaMsg }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; chat: string; msg: WaMsg }>("papeo://wa-message", (e) => cb(e.payload));
}

/** Clique num aviso do WhatsApp no leitor: abre a conversa. */
export function onWaReveal(cb: (r: { id: string; chat: string; message?: string | null; owner?: AccountScope }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; chat: string; message?: string | null; owner?: AccountScope }>("papeo://wa-reveal", (e) => cb(e.payload));
}

/** As etiquetas da conta mudaram (spec 57): pedir a lista de novo. */
export function onWaLabels(cb: (r: { id: string }) => void): Promise<UnlistenFn> {
  return listen<{ id: string }>("papeo://wa-labels", (e) => cb(e.payload));
}

/** Transcrição de um áudio (spec 58): o andamento (trechos feitos e total;
 *  zeros enquanto o áudio é buscado) ou, com `end`, o fim da transcrição da
 *  conta, qualquer que seja o desfecho. */
export type WaTranscribeEvent =
  | { id: string; end: true }
  | { id: string; end?: undefined; chat: string; msg: string; done: number; total: number };

/** Transcrição pedida no Talk ou no e-mail (spec 59): o andamento do
 *  pedido `ticket` (zeros enquanto o arquivo é buscado) ou, com `end`, o
 *  fim. Quem ouve separa o seu pelo número. */
export type TranscribeEvent = { ticket: number; end: true } | { ticket: number; end?: undefined; done: number; total: number };

export function onTranscribe(cb: (r: TranscribeEvent) => void): Promise<UnlistenFn> {
  return listen<TranscribeEvent>("papeo://transcribe", (e) => cb(e.payload));
}

export function onWaTranscribe(cb: (r: WaTranscribeEvent) => void): Promise<UnlistenFn> {
  return listen<WaTranscribeEvent>("papeo://wa-transcribe", (e) => cb(e.payload));
}

/** Modelos de transcrição: instalado, download em andamento ou parado (spec 58). */
export interface SpeechState {
  models: { id: string; bytes: number; memory: number }[];
  installed?: string | null;
  download?: SpeechProgress | null;
  /** Download que parou no meio e pode continuar. */
  partial?: SpeechProgress | null;
  error?: string | null;
  /** Há uma transcrição em andamento. */
  busy: boolean;
}

export interface SpeechProgress {
  model: string;
  done: number;
  total: number;
}

export function onSpeech(cb: (state: SpeechState) => void): Promise<UnlistenFn> {
  return listen<SpeechState>("papeo://speech", (e) => cb(e.payload));
}

/** Mensagem apagada só aqui (R33). */
export function onWaRemoved(cb: (r: { id: string; chat: string; msg: string }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; chat: string; msg: string }>("papeo://wa-removed", (e) => cb(e.payload));
}

/** Digitando, gravando, online e visto por último (R42). */
export function onWaPresence(cb: (r: WaPresence) => void): Promise<UnlistenFn> {
  return listen<WaPresence>("papeo://wa-presence", (e) => cb(e.payload));
}

/** Grupo mudou por outra pessoa (R59): recarregar os dados abertos. */
export function onWaGroup(cb: (r: { id: string; chat: string }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; chat: string }>("papeo://wa-group", (e) => cb(e.payload));
}

/** Status mudaram (R60–R62): pedir `waStatuses`. */
export function onWaStatus(cb: (r: { id: string }) => void): Promise<UnlistenFn> {
  return listen<{ id: string }>("papeo://wa-status", (e) => cb(e.payload));
}

/** Canal aberto (R63): publicação nova ou contagens novas. */
export function onWaChannel(cb: (r: WaChannelEvent) => void): Promise<UnlistenFn> {
  return listen<WaChannelEvent>("papeo://wa-channel", (e) => cb(e.payload));
}

/** Corpo de `wa_upload_bytes` e `talk_upload_bytes`: tamanho do cabeçalho
 * (4 bytes), o cabeçalho em JSON e os bytes do arquivo. */
function packUpload(meta: Record<string, unknown>, data: Uint8Array): Uint8Array {
  const head = new TextEncoder().encode(JSON.stringify(meta));
  const out = new Uint8Array(4 + head.length + data.length);
  new DataView(out.buffer).setUint32(0, head.length, true);
  out.set(head, 4);
  out.set(data, 4 + head.length);
  return out;
}

/** Mensagens antigas que o celular mandou (spec 54): quantas vieram no
 * lote, quantas entraram e se acabaram. */
export type WaOlder = { id: string; chat: string; added: number; received: number; noMore: boolean };
export function onWaOlder(cb: (r: WaOlder) => void): Promise<UnlistenFn> {
  return listen<WaOlder>("papeo://wa-older", (e) => cb(e.payload));
}

/** Conversa limpa noutro aparelho (R31). */
export function onWaCleared(cb: (r: { id: string; chat: string }) => void): Promise<UnlistenFn> {
  return listen<{ id: string; chat: string }>("papeo://wa-cleared", (e) => cb(e.payload));
}

export interface WaLink {
  phase: "unlinked" | "linking" | "interrupted" | "unavailable" | "verifying" | "connecting" | "connected" | "offline";
  /** QR enquanto vincula: `data:image/svg+xml;base64,…` (para um `<img>`). */
  qr?: string | null;
  /** Código de 8 letras (vincular pelo número). */
  code?: string | null;
  expired: boolean;
  loggedOut: boolean;
  storageError?: boolean;
  error?: string | null;
}

export type WaKind =
  | "text"
  | "image"
  | "video"
  | "audio"
  | "voice"
  | "document"
  | "sticker"
  | "location"
  | "contact"
  | "poll"
  | "other";

export interface WaPreview {
  kind: WaKind;
  text: string;
  fromMe: boolean;
  senderName?: string;
  fileName?: string;
  revoked?: boolean;
  /** Linha de chamada (spec 53). */
  call?: WaCallLine;
}

/** Chamada na conversa (spec 53, R6). */
export interface WaCallLine {
  video?: boolean;
  group?: boolean;
  outcome: "missed" | "answeredElsewhere" | "rejectedElsewhere" | "rejected" | "talked" | "unanswered";
  /** Duração da conversa (segundos). */
  secs?: number;
}

/** Problema da chamada em curso. */
export type WaCallProblem = "network" | "codec" | "stalled" | "setup";

/** Situação da chamada em curso. */
export type WaCallState =
  | { state: "calling" | "ringing" | "connecting" | "active" }
  | { state: "trouble"; problem: WaCallProblem }
  | { state: "ended"; talked: boolean; problem?: WaCallProblem };

/** Chamada tocando (faixa, R2). */
export interface WaRing {
  /** Conta. */
  id: string;
  account: string;
  call: string;
  chat: string;
  /** Nenhum em conversa trancada com "Trancadas" fechada (R7). */
  name: string | null;
  locked: boolean;
  video: boolean;
  group: boolean;
  /** Dá para atender pelo leitor (voz, individual). */
  answerable: boolean;
  ts: number;
}

/** A chamada em curso. */
export interface WaLiveCall {
  id: string;
  call: string;
  chat: string;
  name: string | null;
  fromMe: boolean;
  muted: boolean;
  state: WaCallState;
  talkedSecs: number | null;
}

export interface WaCalls {
  ringing: WaRing[];
  live: WaLiveCall | null;
}

export interface WaChat {
  id: string;
  name?: string | null;
  phone?: string | null;
  group: boolean;
  ts: number;
  unread: number;
  muted: boolean;
  last?: WaPreview | null;
  archived: boolean;
  /** Fixada desde (segundos). */
  pinned?: number | null;
  locked: boolean;
  markedUnread: boolean;
  /** Lembrar depois (segundos), só neste computador. */
  remindAt?: number | null;
  /** Prazo das mensagens temporárias (segundos), se ligadas (R50). */
  ephemeral?: number | null;
  /** Guardar até 10.000 mensagens neste computador (spec 54, R7). */
  keepMore?: boolean;
}

export type WaChatAction =
  | { op: "archive"; on: boolean }
  | { op: "pin"; on: boolean }
  | { op: "lock"; on: boolean }
  | { op: "read"; read: boolean }
  | { op: "mute"; hours: number | null }
  | { op: "unmute" }
  | { op: "delete" }
  | { op: "clear" }
  | { op: "remind"; at: number | null };

export type WaMsgAction =
  | { op: "edit"; text: string }
  | { op: "revoke" }
  | { op: "delete" }
  | { op: "star"; on: boolean };

export interface WaLocked {
  count: number;
  /** Não lidas somadas, sem dizer de quais. */
  unread: number;
  open: boolean;
  /** Segundos até "Trancadas" fechar sozinha (aberta). */
  openSecs?: number | null;
  /** Como abrir: PIN do Papeo, autenticação do sistema ou nenhum (criar PIN). */
  method: "pin" | "system" | "none";
}

/** Etiqueta numa mensagem do leitor do WhatsApp (spec 57). */
export interface WaLabel {
  key: string;
  chat: string;
  name: string;
  note?: string;
  /** Quando a etiqueta foi posta (segundos Unix). */
  at: number;
  /** A cópia que a etiqueta guarda da mensagem (texto; sem miniatura). */
  msg: WaMsg;
  /** A cópia do áudio está guardada (toca sem a mensagem na conversa). */
  audio?: boolean;
  chatName: string;
  group: boolean;
  locked: boolean;
  /** Voz ou áudio sem a cópia do arquivo. */
  audioMissing: boolean;
}

export interface WaMsg {
  id: string;
  fromMe: boolean;
  sender?: string;
  senderName?: string;
  ts: number;
  kind: WaKind;
  text?: string;
  fileName?: string;
  mime?: string;
  size?: number;
  seconds?: number;
  /** Miniatura JPEG em base64. */
  thumb?: string;
  /** Largura e altura (foto, vídeo, figurinha), para reservar o espaço. */
  width?: number;
  height?: number;
  quote?: { id: string; sender?: string; text: string; kind: WaKind } | null;
  /** `sender` vazio: a própria reação. */
  reactions?: { sender: string; emoji: string }[];
  edited?: boolean;
  revoked?: boolean;
  starred?: boolean;
  forwarded?: boolean;
  hasMedia?: boolean;
  /** Minhas: enviada, entregue, lida, ouvida (R41). */
  status?: WaStatus;
  /** Só na tela: enviando. */
  pending?: boolean;
  /** Pessoas citadas com "@" (R43). */
  mentions?: { jid: string; name?: string | null }[];
  link?: WaLinkPreview;
  geo?: WaGeo;
  cards?: WaCard[];
  poll?: WaPoll;
  /** Visualização única (R50): só abre no celular. */
  viewOnce?: boolean;
  /** Transcrição do áudio feita neste computador (spec 58). */
  transcript?: string | null;
  /** Linha de chamada (spec 53, R6): mensagem local. */
  call?: WaCallLine;
}

export type WaStatus = "sent" | "delivered" | "read" | "played";

export interface WaLinkPreview {
  url: string;
  title?: string | null;
  description?: string | null;
  /** Miniatura JPEG em base64. */
  thumb?: string | null;
}

export interface WaGeo {
  lat: number;
  lng: number;
  name?: string | null;
  address?: string | null;
}

export interface WaCard {
  name: string;
  /** `wa`: só os dígitos, quando o número tem WhatsApp. */
  phones?: { number: string; wa?: string | null }[];
}

export interface WaPoll {
  options: string[];
  /** Quantas opções cada pessoa marca (0 = quantas quiser). */
  selectable: number;
  /** `voter` vazio: o meu voto. */
  votes?: { voter: string; options: string[] }[];
}

/** Resultado da busca (R46) ou link guardado (R49, `text` = o link). */
export interface WaFound {
  id: string;
  ts: number;
  fromMe: boolean;
  senderName?: string | null;
  kind: WaKind;
  text: string;
}

export interface WaParticipant {
  jid: string;
  /** Número com `+`. */
  phone?: string | null;
  name?: string | null;
  admin: boolean;
  /** Criou o grupo. */
  owner?: boolean;
  /** A própria conta. */
  me?: boolean;
}

/** Configurações do grupo (R55). */
export interface WaGroupSettings {
  announce: boolean;
  locked: boolean;
  approval: boolean;
  /** A própria conta é administradora. */
  admin: boolean;
  /** Participantes, com a própria conta. */
  size: number;
  ephemeral: number;
}

export interface WaProfile {
  name: string;
  about?: string | null;
  phone?: string | null;
  photo?: string | null;
}

export type WaProfileChange = { op: "name"; text: string } | { op: "about"; text: string } | { op: "removePhoto" };

export type WaChatChange =
  | { op: "subject"; text: string }
  | { op: "description"; text: string }
  | { op: "announce"; on: boolean }
  | { op: "locked"; on: boolean }
  | { op: "approval"; on: boolean }
  | { op: "ephemeral"; seconds: number }
  | { op: "removePhoto" };

export type WaMemberAction = "add" | "remove" | "promote" | "demote" | "approve" | "reject";

/** Quem não pôde entrar, sair ou mudar: `code` do WhatsApp (`403` privacidade, `409` já participa…). */
export interface WaMemberFailure {
  jid: string;
  name?: string | null;
  phone?: string | null;
  code: string;
}

export interface WaGroupCreated {
  chat: string;
  failed: WaMemberFailure[];
}

export interface WaJoinRequest {
  jid: string;
  name?: string | null;
  phone?: string | null;
  at?: number | null;
}

export interface WaGroupPreview {
  name: string;
  description?: string | null;
  size?: number | null;
  approval: boolean;
}

/** Prévia (`preview`) ou o grupo em que entrou (`chat`; `pending`: espera aprovação). */
export interface WaJoinResult {
  preview?: WaGroupPreview | null;
  chat?: string | null;
  pending: boolean;
}

/** Dados da conversa (R49). `partial`: sem conexão, só o que está guardado. */
export interface WaChatInfo {
  about?: string | null;
  participants: WaParticipant[];
  /** Contato bloqueado (conversa individual). */
  blocked?: boolean | null;
  /** Ainda participa (grupo). */
  member?: boolean | null;
  media: WaMsg[];
  docs: WaMsg[];
  links: WaFound[];
  /** Configurações do grupo (R55). */
  group?: WaGroupSettings | null;
  /** Prazo das temporárias em segundos (R55). */
  ephemeral?: number | null;
  partial: boolean;
}

/** Presença numa conversa (R42): `typing` com quem (`sender`, em grupo) ou
 * `online`/`lastSeen` do contato. */
/** Cores de fundo do status de texto (R61), na ordem do seletor. */
export const WA_STATUS_COLORS = ["#1e6e4f", "#7e57c2", "#c2185b", "#00838f", "#ef6c00", "#5d4037", "#283593", "#455a64"];

/** Um status (R60–R62): a mensagem (texto, foto ou vídeo com legenda). */
export interface WaStatusItem extends WaMsg {
  /** Fundo do status de texto (`#rrggbb`). */
  background?: string | null;
  /** Já vi (dos outros). */
  seen: boolean;
  /** Meus: quem viu e quando (segundos). */
  viewers?: { jid: string; name?: string | null; at: number }[];
  /** Meus: publicado pelo Papeo (dá para apagar). */
  deletable?: boolean;
}

/** Contato com status das últimas 24 h (R60), do mais antigo ao mais novo. */
export interface WaStatusAuthor {
  jid: string;
  name?: string | null;
  phone?: string | null;
  items: WaStatusItem[];
  /** Quantos ainda não vi. */
  unseen: number;
  /** Hora do mais novo (segundos). */
  last: number;
}

export interface WaStatusFeed {
  authors: WaStatusAuthor[];
  mine: WaStatusItem[];
}

/** Para quem vai o status (R61), pela privacidade do celular. */
export interface WaStatusAudience {
  mode: "contacts" | "except" | "only" | "closeFriends" | "custom" | null;
  /** Quantas pessoas recebem, quando dá para publicar. */
  count?: number | null;
  /** Por que não dá para publicar (frase pronta), ou nada. */
  problem?: string | null;
}

/** Status a publicar (R61). Foto e vídeo levam os bytes e a miniatura JPEG. */
export type WaStatusPost =
  | { kind: "text"; text: string; background: string }
  | { kind: "image"; caption?: string | null }
  | { kind: "video"; caption?: string | null; seconds: number };

/** Canal que sigo (R63). */
export interface WaChannel {
  jid: string;
  name: string;
  description?: string | null;
  subscribers: number;
  verified: boolean;
  muted: boolean;
  /** `owner`, `admin`, `subscriber` ou `guest`. */
  role?: string | null;
}

/** Publicação de canal (R63, R64): a mensagem e as contagens. `poll.votes`
 * traz só o meu voto (`voter` vazio). */
export interface WaChannelPost extends WaMsg {
  serverId: number;
  /** Reações contadas, da mais usada para a menos. */
  counts: { emoji: string; count: number }[];
  /** A minha reação, se houver. */
  myReaction?: string | null;
  /** Votos por opção, na ordem de `poll.options`. */
  pollCounts?: number[] | null;
}

/** Evento do canal aberto: publicação nova ou contagens de uma. */
export type WaChannelEvent =
  | { id: string; channel: string; kind: "post"; post: WaChannelPost }
  | {
      id: string;
      channel: string;
      kind: "counts";
      serverId: number;
      counts: { emoji: string; count: number }[];
      pollCounts?: number[] | null;
    };

/** Prévia do canal pelo link (R65); `following` = já sigo. */
export interface WaChannelPreview extends WaChannel {
  following: boolean;
}

/** Ação num canal (R64, R65). */
export type WaChannelAction =
  | { op: "react"; serverId: number; emoji: string }
  | { op: "vote"; serverId: number; options: string[] }
  | { op: "follow" }
  | { op: "unfollow" }
  | { op: "mute"; on: boolean };

/** Comunidade de que participo (R66). */
export interface WaCommunity {
  jid: string;
  name: string;
  /** Grupos dela de que participo. */
  joined: number;
}

/** Grupo de uma comunidade (R66). */
export interface WaCommunityGroup {
  jid: string;
  name: string;
  size?: number | null;
  /** Avisos da comunidade. */
  announcement: boolean;
  /** Participo: abre a conversa. */
  member: boolean;
}

export interface WaPresence {
  id: string;
  chat: string;
  typing?: "typing" | "recording" | "idle" | null;
  sender?: string | null;
  senderName?: string | null;
  online?: boolean | null;
  lastSeen?: number | null;
}

export interface TalkRoom {
  token: string;
  name: string;
  /** 1 a dois, 2 grupo, 3 pública, 4 novidades, 5 ex-conversa a dois, 6 anotações. */
  kind: number;
  unread: number;
  mention: boolean;
  favorite: boolean;
  activity: number;
  last?: { author: string; text: string; own: boolean } | null;
  lastId: number;
  readOnly: boolean;
  hasCall: boolean;
  avatarVersion: string;
}

export interface TalkFile {
  id: string;
  name: string;
  path: string;
  mime: string;
  size: number;
  preview: boolean;
}

export interface TalkMessage {
  id: number;
  author: string;
  authorId: string;
  own: boolean;
  time: number;
  text: string;
  system: boolean;
  files: TalkFile[];
  parent?: { id: number; author: string; text: string } | null;
  reactions: { emoji: string; count: number; mine: boolean }[];
  replyable: boolean;
}

/** A cópia que a etiqueta guarda da mensagem (spec 60, R5). */
export interface TalkKept {
  id: number;
  author: string;
  own: boolean;
  time: number;
  text: string;
  /** Nomes dos arquivos da mensagem. */
  files: string[];
  /** Apagada no servidor: a cópia saiu junto. */
  deleted: boolean;
}

/** Uma mensagem etiquetada do leitor do Talk (spec 60). */
export interface TalkLabel {
  /** Token da conversa. */
  room: string;
  /** Nome da conversa quando a etiqueta foi posta. */
  roomName: string;
  name: string;
  note: string;
  /** Quando a etiqueta foi posta (segundos Unix). */
  at: number;
  msg: TalkKept;
}

export interface TalkChunk {
  messages: TalkMessage[];
  last: number;
  first: number;
  more: boolean;
}

export interface TalkMention {
  insert: string;
  label: string;
}

export function onSync(cb: (s: SyncStatus) => void): Promise<UnlistenFn> {
  return listen<SyncStatus>("papeo://sync", (e) => cb(e.payload));
}

export function onOrganizer(cb: (o: Organizer) => void): Promise<UnlistenFn> {
  return listen<Organizer>("papeo://organizer", (e) => cb(e.payload));
}

/** O estado recebido é o atual ou mais novo (não uma resposta atrasada)? */
/** A conta aparece na barra lateral: do modo atual, ou à vista (aberta, numa
 * metade da tela dividida ou numa janela separada) mesmo fora do modo. */
export function inSidebar(snap: Snapshot, s: ServiceView): boolean {
  return (
    s.inMode ||
    s.id === snap.active ||
    !!s.detached ||
    !!snap.split?.panes.includes(s.id)
  );
}

export function fresher(next: Snapshot, current: Snapshot): Snapshot {
  return next.rev >= current.rev ? next : current;
}

export async function onState(current: () => Snapshot, cb: (s: Snapshot) => void): Promise<UnlistenFn> {
  const receiver = stateReceiver(current, cb, api.getState);
  const stop = await listen<StateEvent>("papeo://state", (e) => receiver.receive(e.payload));
  return () => { receiver.dispose(); stop(); };
}

export function onCommand(cb: (cmd: string) => void): Promise<UnlistenFn> {
  return listen<string>("papeo://command", (e) => cb(e.payload));
}

export function onDownload(
  cb: (d: { id: number; fileName: string; success: boolean }) => void,
): Promise<UnlistenFn> {
  return listen<{ id: number; fileName: string; success: boolean }>("papeo://download", (e) =>
    cb(e.payload),
  );
}

/** Texto curto da situação da atualização. */
export function updateLabel(update: UpdateStatus): string {
  switch (update.state) {
    case "checking":
      return t("Verificando…");
    case "upToDate":
      return t("Você está na versão mais recente.");
    case "available":
      return t("Versão {versao} disponível.", { versao: update.version });
    case "installing":
      return update.percent != null
        ? t("Baixando atualização… {pct}%", { pct: update.percent })
        : t("Baixando atualização…");
    case "failed":
      return update.message;
    default:
      return "";
  }
}

/** Um dia: a espera da instalação sozinha depois de a versão aparecer. */
const AUTO_AFTER_SECS = 24 * 60 * 60;

/** O que a instalação sozinha fará com a versão disponível (spec 10, R16);
 * vazio quando ela está desligada ou não há versão. */
export function autoUpdateLabel(update: UpdateStatus, auto: boolean, nowSecs: number): string {
  if (!auto || update.state !== "available") return "";
  if (update.autoError) return t("A instalação sozinha falhou e será tentada de novo mais tarde: {erro}", { erro: update.autoError });
  if (update.seen == null) return t("Não foi possível guardar quando esta versão apareceu: instale pelo botão.");
  const due = update.seen + AUTO_AFTER_SECS;
  if (nowSecs < due) {
    const when = new Date(due * 1000).toLocaleString(locale(), { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
    return t("Será instalada sozinha a partir de {quando}, com o computador parado.", { quando: when });
  }
  return t("Será instalada sozinha quando o computador estiver parado e não houver nada por enviar ou salvar. Para não esperar, use o botão.");
}

/** "Há algo por enviar" desta janela (spec 10, R11). */
export const holdUpdate = createUpdateHold((hold) => api.setUpdateHold(hold), { reset: true });

export const isMac = navigator.userAgent.includes("Mac");
export const isWindows = navigator.userAgent.includes("Windows");
export const PIN_MIN = 4;
export const PIN_MAX = 64;
export const modKey = isMac ? "⌘" : "Ctrl";

// "Com redução do macOS" só existe no Mac (no Windows, a redução do sistema
// já é o padrão e começa na hora).
export const VOICE_OPTIONS: { value: VoiceCapture; label: string; description: string }[] = isMac
  ? [
      {
        value: "instant",
        label: tk("Instantânea"),
        description: tk("Grava no toque, com o som do microfone como ele chega, sem tratamento."),
      },
      {
        value: "enhanced",
        label: tk("Instantânea com limpeza do Papeo"),
        description: tk("Grava no toque e tira o ruído de fundo (ventilador, teclado, rua), deixando a voz num volume constante."),
      },
      {
        value: "clean",
        label: tk("Redução do macOS"),
        description: tk("O macOS tira eco e ruído, mas o começo da gravação pode atrasar cerca de 1 segundo."),
      },
    ]
  : [
      {
        value: "instant",
        label: tk("Padrão do Windows"),
        description: tk("Grava no toque, com a redução de eco e ruído de sempre do Windows."),
      },
      {
        value: "enhanced",
        label: tk("Com limpeza do Papeo"),
        description: tk("Grava no toque e tira mais ruído de fundo (ventilador, teclado, rua), deixando a voz num volume constante."),
      },
    ];

export const KIND_META: Record<ServiceKind, { label: string; color: string; hint: string }> = {
  whatsapp: { label: "WhatsApp", color: "#25d366", hint: "web.whatsapp.com" },
  telegram: { label: "Telegram", color: "#2aabee", hint: "web.telegram.org" },
  discord: { label: "Discord", color: "#5865f2", hint: "discord.com" },
  gmail: { label: "Gmail", color: "#ea4335", hint: "mail.google.com" },
  outlook: { label: "Outlook", color: "#0a64b8", hint: tk("Pessoal ou Microsoft 365") },
  email: { label: tk("Outro e-mail"), color: "#0f766e", hint: tk("Webmail (Roundcube e outros)") },
  custom: { label: tk("Outro site"), color: "#8b5cf6", hint: tk("Qualquer endereço https") },
  slack: { label: "Slack", color: "#611f69", hint: "app.slack.com" },
  teams: { label: "Teams", color: "#4b53bc", hint: tk("Trabalho ou pessoal") },
  nextcloud: { label: "Nextcloud Talk", color: "#0082c9", hint: tk("No servidor da sua empresa") },
};

/** Paleta para diferenciar contas; tons escuros o bastante para ícone branco. */
export const SERVICE_COLORS = [
  { value: "#16a34a", label: tk("Verde") },
  { value: "#0ea5e9", label: tk("Azul-claro") },
  { value: "#2563eb", label: tk("Azul") },
  { value: "#7c3aed", label: tk("Roxo") },
  { value: "#db2777", label: tk("Rosa") },
  { value: "#dc2626", label: tk("Vermelho") },
  { value: "#ea580c", label: tk("Laranja") },
  { value: "#ca8a04", label: tk("Amarelo") },
  { value: "#0d9488", label: tk("Verde-água") },
  { value: "#475569", label: tk("Cinza") },
];

export const EMOJI_SUGGESTIONS = ["🏠", "💼", "❤️", "👨‍👩‍👧", "🎓", "🛒", "⭐", "🔒", "⚽", "🚀"];

export function serviceColor(service: Pick<ServiceView, "kind" | "color">): string {
  return service.color ?? KIND_META[service.kind].color;
}

export function mediaPolicy(service: Pick<ServiceView, "kind" | "media">): MediaPolicy {
  return (
    service.media ??
    (isMessenger(service) || ["discord", "slack", "teams", "nextcloud"].includes(service.kind) ? "allow" : "ask")
  );
}

/** WhatsApp e Telegram: conversas que dá para abrir e responder. */
export function isMessenger(service: Pick<ServiceView, "kind">): boolean {
  return service.kind === "whatsapp" || service.kind === "telegram";
}

/** Caixas de e-mail: o assunto aberto faz as vezes da conversa. */
export function isEmail(service: Pick<ServiceView, "kind">): boolean {
  return service.kind === "gmail" || service.kind === "outlook" || service.kind === "email";
}

/** Tipos em que a pessoa informa o endereço. */
export function needsUrl(kind: ServiceKind): boolean {
  return kind === "custom" || kind === "email" || kind === "nextcloud";
}

/** Outlook: endereço de quem entra com conta de trabalho ou escola. */
export const OUTLOOK_WORK_URL = "https://outlook.office.com/mail/";

/** Teams: endereço de quem entra com conta pessoal (o padrão é o de
 * trabalho ou escola). */
export const TEAMS_PERSONAL_URL = "https://teams.live.com/v2/";

/** Tipos cujo endereço muda de uma conta para outra (vale ao duplicar). */
export function keepsUrl(kind: ServiceKind): boolean {
  return needsUrl(kind) || kind === "outlook" || kind === "teams";
}

export const MEDIA_OPTIONS: { value: MediaPolicy; label: string }[] = [
  { value: "allow", label: tk("Permitir") },
  { value: "ask", label: tk("Perguntar") },
  { value: "block", label: tk("Bloquear") },
];

export const MODE_LABEL: Record<Mode, string> = {
  all: tk("Todas"),
  work: tk("Trabalho"),
  personal: tk("Pessoal"),
};

export const CONTEXT_OPTIONS: { value: ServiceContext | null; label: string }[] = [
  { value: "work", label: tk("Trabalho") },
  { value: "personal", label: tk("Pessoal") },
  { value: null, label: tk("Os dois") },
];

export const MODE_CHOICE_OPTIONS: { value: ModeChoice; label: string }[] = [
  { value: "all", label: tk("Todas as contas") },
  { value: "work", label: tk("Só trabalho") },
  { value: "personal", label: tk("Só pessoal") },
  { value: "auto", label: tk("Pelo expediente") },
];

/** Separa trabalho e pessoal: alguma conta marcada ou modo escolhido. */
export function usesModes(snap: Pick<Snapshot, "services" | "settings">): boolean {
  return snap.settings.mode !== "all" || snap.services.some((s) => s.context);
}

/** Troca rápida: trabalho ↔ pessoal (de "todas", vai para trabalho). */
export function nextMode(mode: Mode): Mode {
  return mode === "work" ? "personal" : "work";
}

export const THEME_OPTIONS: { value: Appearance; label: string }[] = [
  { value: "system", label: tk("Sistema") },
  { value: "light", label: tk("Claro") },
  { value: "dark", label: tk("Escuro") },
  { value: "oled", label: "OLED" },
];

export const PREVIEW_OPTIONS: { value: NotificationPreview; label: string }[] = [
  { value: "full", label: tk("Completa") },
  { value: "sender", label: tk("Só remetente") },
  { value: "hidden", label: tk("Oculta") },
];

export const LOCK_OPTIONS = [
  { minutes: 0, label: tk("Ao esconder a janela") },
  { minutes: 1, label: tk("1 min sem usar") },
  { minutes: 5, label: tk("5 min sem usar") },
  { minutes: 15, label: tk("15 min sem usar") },
  { minutes: 60, label: tk("1 hora sem usar") },
];

/** Site personalizado sem criptografia (http). */
export function isInsecure(service: Pick<ServiceView, "url">): boolean {
  return service.url.startsWith("http://");
}

/** Serviços em que a busca de conversas funciona (WhatsApp e Telegram). */
export function searchable(service: Pick<ServiceView, "kind">): boolean {
  return isMessenger(service);
}

/** Créditos e links mostrados em Configurações → Sobre. */
export const ABOUT = {
  author: "Ygor Moura",
  profile: "https://github.com/ygormteus",
  repo: "https://github.com/ygormteus/papeo",
  issues: "https://github.com/ygormteus/papeo/issues",
};

export const RELOAD_OPTIONS = [
  { mb: 0, label: tk("Nunca") },
  { mb: 1536, label: tk("Acima de 1,5 GB") },
  { mb: 2048, label: tk("Acima de 2 GB") },
  { mb: 3072, label: tk("Acima de 3 GB") },
  { mb: 4096, label: tk("Acima de 4 GB") },
];

/** Espera para desfazer o envio de e-mail (spec 16). */
export const UNDO_OPTIONS = [
  { secs: 0, label: tk("Desligado") },
  { secs: 5, label: tk("5 segundos") },
  { secs: 10, label: tk("10 segundos") },
  { secs: 20, label: tk("20 segundos") },
];

export const HIBERNATE_OPTIONS = [
  { minutes: 0, label: tk("Seguir perfil") },
  { minutes: 15, label: tk("15 min") },
  { minutes: 30, label: tk("30 min") },
  { minutes: 60, label: tk("1 hora") },
  { minutes: 120, label: tk("2 horas") },
];

/** Notificações deste serviço estão silenciadas agora (toggle ou temporário). */
export function isMuted(service: Pick<ServiceView, "notifications" | "mutedUntil">): boolean {
  return !service.notifications || (service.mutedUntil ?? 0) > Date.now() / 1000;
}

export function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) {
    const gb = (bytes / 1024 ** 3).toFixed(1);
    return `${locale() === "pt-BR" ? gb.replace(".", ",") : gb} GB`;
  }
  return `${Math.round(bytes / 1024 ** 2)} MB`;
}

export function formatClock(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
}

export function parseClock(value: string): number | null {
  const match = /^(\d{1,2}):(\d{2})$/.exec(value);
  if (!match) return null;
  const h = Number(match[1]);
  const m = Number(match[2]);
  return h < 24 && m < 60 ? h * 60 + m : null;
}

/** "até 14:30", "até reativar"… para o não perturbe e silêncio temporário. */
export function untilLabel(untilSecs: number | null | undefined): string {
  if (!untilSecs) return "";
  if (untilSecs >= Number.MAX_SAFE_INTEGER / 1000) return t("até reativar");
  const d = new Date(untilSecs * 1000);
  return t("até {hora}", { hora: `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}` });
}

export const STATUS_LABEL: Record<ServiceStatus, string> = {
  ok: tk("Em memória"),
  sleeping: tk("Dormindo"),
  loggedOut: tk("Desconectado"),
  unresponsive: tk("Não responde"),
};

/** Recusa do Nextcloud (401/403) nas listas de arquivos (spec 51, R3):
 *  só com ela a tela Arquivos oferece "Conectar de novo". */
const CLOUD_AUTH_MARK = "papeo-auth:";
export function isCloudAuthError(err: unknown): boolean {
  return typeof err === "string" && err.startsWith(CLOUD_AUTH_MARK);
}

export function errorMessage(err: unknown): string {
  if (isCloudAuthError(err)) return (err as string).slice(CLOUD_AUTH_MARK.length);
  if (isStaleMail(err)) return (err as string).slice(STALE_MARK.length);
  if (isOfflineMail(err)) return (err as string).slice(OFFLINE_MARK.length);
  return typeof err === "string" ? err : err instanceof Error ? err.message : t("Algo deu errado.");
}

export type MenuItem = {
  label: string;
  icon: Component<{ size?: number }>;
  run: () => void;
  danger?: boolean;
};

/** Arquivo aberto ou salvo no editor (spec 35 R30). `at` em segundos Unix. */
export interface RecentDoc {
  path: string;
  name: string;
  dir: string;
  at: number;
  exists: boolean;
  /** `pdf` abre no leitor; `sheet`, no editor de planilhas; `docx`, no de documentos. */
  kind: "sheet" | "pdf" | "docx";
}

/** A lista de documentos recentes mudou. */
export function onDocs(cb: () => void): Promise<UnlistenFn> {
  return listen("papeo://docs", () => cb());
}

// ---- Planilhas (spec 35 etapa 5) ----
// A janela `sheet-<n>` só recebe os comandos `sheet_*` (capability `sheets`);
// o documento é o da própria janela (o backend o identifica pelo rótulo).
// Abas, linhas e colunas contam a partir de 0 (A1 = linha 0, coluna 0);
// `freeze` recebe quantidades (linhas e colunas congeladas).

/** Estilo resolvido de uma célula (só o que difere do padrão vem preenchido). */
export interface SheetStyle {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  /** `#rrggbb` */
  color?: string;
  fill?: string;
  h?: "general" | "left" | "center" | "right" | "fill" | "justify" | "centerContinuous" | "distributed";
  v?: "top" | "center" | "bottom" | "justify" | "distributed";
  wrap?: boolean;
  /** pontos */
  size?: number;
  font?: string;
  /** Código do formato de número na forma do arquivo (`#,##0.00`). */
  numFmt?: string;
}

export interface SheetCell {
  r: number;
  c: number;
  /** Texto já formatado no idioma. */
  text: string;
  /** Índice em `SheetView.styles`. */
  style: number;
  /** Cor pedida pelo formato de número (`#rrggbb`). */
  color?: string;
  /** Número: à direita no alinhamento geral. */
  num?: boolean;
  /** Erro/lógico: centralizado no alinhamento geral. */
  center?: boolean;
  /** Fórmula que o Papeo não calcula: valor gravado (R14). */
  uncalc?: boolean;
  circular?: boolean;
  formula?: boolean;
  /** `#DESPEJAR!`: o que impede a matriz dinâmica (spec 45, R6, R8). `at`:
   *  célula ocupada ou mesclada [linha, coluna]. */
  spill?: { why: "cell" | "merge" | "edge" | "size"; at?: [number, number] };
}

export interface SheetView {
  cells: SheetCell[];
  styles: Record<number, SheetStyle>;
  /** Larguras em caracteres (Excel) das colunas com largura própria no trecho. */
  cols: { c: number; w: number }[];
  /** Alturas em pontos das linhas com altura própria no trecho. */
  rows: { r: number; h: number }[];
  /** Mesclas que tocam o trecho: [r1, c1, r2, c2]. */
  merges: [number, number, number, number][];
  /** Áreas derramadas que tocam o trecho: [r1, c1, r2, c2], origem no canto
   *  superior esquerdo; as outras células são só de leitura (spec 45). */
  spills: [number, number, number, number][];
  /** Linhas e colunas congeladas. */
  freeze: [number, number] | null;
  /** Largura padrão em caracteres e altura padrão em pontos. */
  defaultColWidth: number;
  defaultRowHeight: number;
  /** Última linha/coluna com conteúdo na aba (para a rolagem). */
  lastRow: number;
  lastCol: number;
}

export interface SheetMeta {
  /** Nome do arquivo (ou "Pasta1" na nova). */
  title: string;
  path: string | null;
  modified: boolean;
  sheets: string[];
  canUndo: boolean;
  canRedo: boolean;
  /** Fórmulas e números na forma deste idioma (R12). */
  lang: "pt" | "en";
}

export type SheetFormatChange = {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  /** `null`: automática / sem preenchimento / geral. */
  color?: string | null;
  fill?: string | null;
  h?: SheetStyle["h"] | null;
  v?: SheetStyle["v"] | null;
  wrap?: boolean;
  /** Forma do arquivo; `"General"` volta para Geral. */
  numFmt?: string;
};

export type SheetRange = [number, number, number, number];
export type SheetStructOp = "insertRows" | "deleteRows" | "insertCols" | "deleteCols";

/** Erros vêm como código (`blocked.table`, `badFormula:5`…): `sheetError` traduz. */
export const sheetApi = {
  /** Janela principal: planilha nova (R1) ou abrir (diálogo; R2). */
  newSheet: () => invoke<void>("sheet_new"),
  openSheet: (path?: string) => invoke<void>("sheet_open", { path: path ?? null }),
  /** "Abrir do computador…" de Documentos: um diálogo para .xlsx, .csv,
   *  .docx e .pdf; o editor sai da extensão (spec 35 R29). */
  openAny: () => invoke<void>("docs_open"),
  /** Abre um PDF no leitor (spec 36 R11); sem caminho, pergunta. */
  openPdf: (path?: string) => invoke<void>("pdf_open", { path: path ?? null }),
  /** Documento de texto novo, em A4 (spec 50 R1). */
  newDoc: () => invoke<void>("writer_new"),
  /** Abre um `.docx` (R2); sem caminho, pergunta. */
  openDoc: (path?: string) => invoke<void>("writer_open", { path: path ?? null }),
  /** "Juntar PDFs…" (spec 37 R26): a pessoa escolhe os arquivos no diálogo
   *  do sistema; o resultado abre numa janela nova, ainda sem arquivo, sem
   *  proteção. Arquivo com senha (spec 46 R20): erro `mergePassword:<nome>`
   *  (ou `mergeWrongPassword:<nome>`); a chamada com `password` continua com
   *  os mesmos arquivos e `cancel` desiste (ver `mergeWithPasswords`).
   *  Outros erros: `mergeFew`, `mergeMany`, `mergeExpired` (senha sem pedido
   *  à espera: cancelado ou app bloqueado), `notPdf`, `pdfTooLarge`,
   *  `encryptedUnsupported`, `corrupt`, `permCopy`, `permAssemble`,
   *  `editUnsupported`. */
  mergePdfs: (password?: string, cancel?: boolean) =>
    invoke<void>("pdf_merge", { password: password ?? null, cancel: cancel ?? null }),

  meta: () => invoke<SheetMeta>("sheet_meta"),
  view: (sheet: number, range: SheetRange) => invoke<SheetView>("sheet_view", { sheet, range }),
  /** Texto do editor (fórmula na forma da tela). */
  input: (sheet: number, r: number, c: number) => invoke<string>("sheet_input", { sheet, r, c }),
  /** Grava o texto digitado (número, data, `=fórmula`, texto). */
  set: (sheet: number, r: number, c: number, text: string) => invoke<void>("sheet_set", { sheet, r, c, text }),
  clear: (sheet: number, range: SheetRange) => invoke<void>("sheet_clear", { sheet, range }),
  format: (sheet: number, range: SheetRange, change: SheetFormatChange) =>
    invoke<void>("sheet_format", { sheet, range, change }),
  /** Avisos (R11) antes de inserir/excluir, renomear ou excluir aba; já traduzidos. */
  warnings: (sheet: number) => invoke<string[]>("sheet_warnings", { sheet }),
  structure: (sheet: number, op: SheetStructOp, at: number, n: number) =>
    invoke<void>("sheet_structure", { sheet, op, at, n }),
  colWidth: (sheet: number, c1: number, c2: number, width: number | null) =>
    invoke<void>("sheet_col_width", { sheet, c1, c2, width }),
  rowHeight: (sheet: number, r: number, height: number | null) =>
    invoke<void>("sheet_row_height", { sheet, r, height }),
  freeze: (sheet: number, rows: number, cols: number) => invoke<void>("sheet_freeze", { sheet, rows, cols }),
  merge: (sheet: number, range: SheetRange) => invoke<void>("sheet_merge", { sheet, range }),
  unmerge: (sheet: number, range: SheetRange) => invoke<void>("sheet_unmerge", { sheet, range }),
  addTab: (name: string) => invoke<number>("sheet_add_tab", { name }),
  renameTab: (sheet: number, name: string) => invoke<void>("sheet_rename_tab", { sheet, name }),
  moveTab: (from: number, to: number) => invoke<void>("sheet_move_tab", { from, to }),
  deleteTab: (sheet: number) => invoke<void>("sheet_delete_tab", { sheet }),
  undo: () => invoke<boolean>("sheet_undo"),
  redo: () => invoke<boolean>("sheet_redo"),
  /** Copiar: texto separado por tabulação (R7) e os dados internos (fórmulas e formatos). */
  copy: (sheet: number, range: SheetRange) => invoke<{ tsv: string; data: string }>("sheet_copy", { sheet, range }),
  /** Colar em (r, c): `data` interno se veio do Papeo, senão o texto. */
  paste: (sheet: number, r: number, c: number, tsv: string, data: string | null) =>
    invoke<SheetRange>("sheet_paste", { sheet, r, c, tsv, data }),
  /** Salvar (R8): `null` se a pessoa cancelou o diálogo. */
  /** Grava a pasta; num `.csv`, só os valores da aba `sheet` (R26). Sem
   *  `csvOk`, um `.csv` ainda não confirmado nesta janela falha com
   *  `csvConfirm`: a interface avisa da perda e chama de novo com `true`
   *  (o caminho escolhido fica guardado no backend). `null`: cancelado. */
  /** Erros: `csvConfirm` (repetir com `csvOk`), `changedOnDisk` (o arquivo
   *  mudou fora do Papeo; repetir com `force` para sobrescrever). */
  save: (sheet: number, csvOk = false, force = false) =>
    invoke<string | null>("sheet_save", { sheet, csvOk, force }),
  saveAs: (sheet: number) => invoke<string | null>("sheet_save_as", { sheet }),
  /** Fecha a janela; `discard` descarta mudanças (depois da pergunta R15). */
  close: (discard: boolean) => invoke<void>("sheet_close", { discard }),
  /** "Cancelar" na pergunta de fechar (ou salvar cancelado): a saída do app para. */
  cancelClose: () => invoke<void>("sheet_cancel_close"),
};

/** Evento do backend pedindo o "Fechar" do editor em janela (spec 38, R6). */
export const MAIL_COMPOSE_CLOSE = "mail-compose-close";

/** Evento do backend pedindo a pergunta Salvar/Descartar/Cancelar (R15). */
export const SHEET_ASK_CLOSE = "sheet-ask-close";
/** Erro fora de um comando (arquivo arrastado que não abriu): código para `sheetError`. */
export const SHEET_ERROR = "sheet-error";
/** "Abrir do Nextcloud" em Documentos (também na camada `docs-*`): a
 *  interface troca para a tela Arquivos (spec 51, R2). Só navega. */
export const SHOW_FILES = "papeo://show-files";
/** As contas Nextcloud mudaram (a `ui` avisa): a tela Documentos, também
 *  na camada `docs-*`, relê se mostra "Abrir do Nextcloud". */
export const CLOUD_ACCOUNTS = "papeo://cloud-accounts";

// ---- Leitor de PDF (spec 36, tarefas 2 e 3) ----
// A janela `pdf-<n>` só recebe os comandos `pdf_*` da capability `pdf`; o
// arquivo é o da própria janela. As imagens vêm do protocolo `papeo-pdf`.

export interface PdfMeta {
  title: string;
  path: string | null;
  /** Tamanho de cada página em pontos, já com /Rotate. */
  pages: { w: number; h: number }[];
  lang: "pt" | "en";
  /** Onde a pessoa parou da última vez (spec 36 R9); `null` sem registro. */
  position: { page: number; zoom: number } | null;
  /** Documento com assinatura digital: editar a invalida (spec 37 R8). */
  signed: boolean;
  /** Documento com formulário: oferece "Salvar como achatado…" (spec 37 R16). */
  form: boolean;
  /** Anexo sem arquivo no disco: salvar pede "Salvar como" (spec 37 R7). */
  attachment: boolean;
  /** Estado da edição (spec 37). */
  edit: PdfEdit;
  /** Pede a senha de abertura: sem páginas até `unlock` (spec 46 R1). */
  locked: boolean;
  /** Proteção do PDF cifrado (spec 46); `null` sem proteção. Nunca a senha. */
  protection: PdfProtection | null;
  /** Resultado de "Juntar PDFs…" com algum arquivo que pedia senha: o
   *  "Salvar como" avisa e sugere proteger (spec 46 R20). */
  protectedSources?: boolean;
}

// ---- PDF protegido por senha (spec 46) ----

/** Permissões do `/P` do PDF (R8). */
export interface PdfPermissions {
  print: boolean;
  printHigh: boolean;
  copy: boolean;
  annotate: boolean;
  fill: boolean;
  modify: boolean;
  assemble: boolean;
}

export interface PdfProtection {
  /** `rc4-40`, `rc4-128`, `aes-128`, `aes-256` ou `unknown`. */
  algorithm: string;
  revision: number;
  permissions: PdfPermissions;
  /** Liberado com a senha de dono: tudo permitido (R9). */
  owner: boolean;
  /** Abrir pede senha. */
  userPassword: boolean;
  /** Por que "Atualizar para AES-256" não dá (liberado como dono):
   *  `password` (a senha de abertura não se refaz igual) ou `samePassword`
   *  (dono igual à de abertura, com restrições). Ausente: dá. */
  upgradeBlocked?: "password" | "samePassword";
}

/** Proteção da cópia em "Salvar como", "Extrair páginas" e "Salvar como
 *  achatado" (R15–R18). */
export type PdfProtect =
  | { mode: "keep" }
  | { mode: "none" }
  | { mode: "upgrade" }
  | { mode: "new"; user: string; owner: string; permissions: PdfPermissions };

// ---- Edição de PDF (spec 37) ----
// Coordenadas em pontos, origem no topo, no referencial das páginas de
// `pdf_meta` (já com /Rotate). Cores de 0 a 1.

export interface PdfRgb { r: number; g: number; b: number }
export interface PdfPoint { x: number; y: number }
export interface PdfBox { x: number; y: number; w: number; h: number }

export type PdfAnnotKind =
  | { type: "markup"; kind: "highlight" | "underline" | "strikeOut" | "squiggly"; rects: PdfBox[] }
  | { type: "note"; at: PdfPoint; text: string }
  | { type: "textBox"; rect: PdfBox; text: string; size: number; border: number | null }
  | { type: "ink"; strokes: PdfPoint[][]; width: number }
  | { type: "shape"; kind: "rectangle" | "ellipse"; rect: PdfBox; width: number; fill: PdfRgb | null }
  | { type: "line"; from: PdfPoint; to: PdfPoint; width: number; arrow: boolean };

export interface PdfAnnotation {
  kind: PdfAnnotKind;
  color: PdfRgb;
  /** Autor (R12); `null` fica sem autor. */
  author?: string | null;
}

/** Valor de um campo de formulário (spec 37 R15). */
export type PdfFieldValue =
  | { type: "text"; text: string }
  /** Caixa ou opção: nome do estado ligado; `null` desliga. */
  | { type: "state"; state: string | null }
  /** Suspensa ou lista: valores de exportação. */
  | { type: "choice"; values: string[] };

/** Uma alteração. `index` é a posição na lista de anotações da página como
 *  ela está quando a operação se aplica (só excluir desloca as seguintes). */
export type PdfOp =
  | { op: "addAnnotation"; page: number; annotation: PdfAnnotation }
  | { op: "replaceAnnotation"; page: number; index: number; annotation: PdfAnnotation }
  | { op: "deleteAnnotation"; page: number; index: number }
  | { op: "addText"; page: number; at: PdfPoint; text: string; size: number; color: PdfRgb }
  | { op: "cover"; page: number; rect: PdfBox; color: PdfRgb }
  /** Todos os campos com o nome completo `name` (R15). */
  | { op: "setField"; name: string; value: PdfFieldValue }
  /** Assinatura visual como conteúdo da página (R17, R19). */
  | { op: "stamp"; page: number; rect: PdfBox; color: PdfRgb; mark: PdfMark }
  /** Troca o texto do trecho `run` (o `index` de `PdfTextRun`) na mesma
   *  fonte (R21). */
  | { op: "replaceText"; page: number; run: number; text: string }
  /** Páginas (R24, R25): posições como estão quando a operação se aplica.
   *  Gira `quarters` quartos de volta no sentido horário (1 a 3). */
  | { op: "rotatePages"; pages: number[]; quarters: number }
  /** Pelo menos uma página fica. */
  | { op: "deletePages"; pages: number[] }
  /** Tira as páginas e põe todas juntas na posição `to` da lista que sobra. */
  | { op: "movePages"; pages: number[]; to: number }
  /** Cada página ganha uma cópia logo depois dela. */
  | { op: "duplicatePages"; pages: number[] }
  | { op: "insertBlank"; at: number; width: number; height: number }
  /** Feita pelo backend em `insertFrom` (o arquivo escolhido no diálogo). */
  | { op: "insertPages"; at: number; source: number };

/** Um trecho de texto da página (uma linha, na mesma fonte), para trocar
 *  ou cobrir (R21, R22). Coordenadas da tela, em pontos. */
export interface PdfTextRun {
  index: number;
  text: string;
  rect: PdfRect;
  /** Onde um texto novo por cima começa (mesma linha de base). */
  at: PdfPoint;
  size: number;
  color: PdfRgb;
  /** Na horizontal da tela: só então dá para escrever por cima. */
  upright: boolean;
  /** Caracteres que a troca aceita. */
  chars: string;
  /** Por que não dá para trocar: `fontNotEmbedded`, `type3`, `encoding`,
   *  `noUnicode`, `invisible`. */
  refusal: string | null;
  /** Cor do fundo em volta (para cobrir). */
  background: PdfRgb;
}

/** O que a assinatura visual desenha: traço (pontos de 0 a 1 no retângulo,
 *  origem no topo), nome na fonte manuscrita ou imagem PNG em base64. */
export type PdfMark =
  | { type: "ink"; strokes: PdfPoint[][]; width: number }
  | { type: "typed"; text: string }
  | { type: "image"; png: string };

/** Assinatura guardada para reuso (R18). */
export interface PdfSignature {
  id: string;
  mark: PdfMark;
}

/** Widget de um campo na página: `index` na lista da página, `rect` na tela,
 *  `on` o estado ligado (caixa e opção). */
export interface PdfFieldWidget {
  index: number;
  rect: PdfRect;
  on: string | null;
  rotation: number;
}

/** Campo de formulário com widgets na página (spec 37 R14). */
export interface PdfFormField {
  /** Nome completo (os `/T` unidos por ponto): identifica o campo. */
  name: string;
  kind: "text" | "check" | "radio" | "combo" | "list";
  readOnly: boolean;
  required: boolean;
  multiline: boolean;
  password: boolean;
  comb: boolean;
  /** Suspensa que aceita texto livre. */
  editable: boolean;
  multiSelect: boolean;
  /** Opção que não desliga clicando de novo. */
  noToggleOff: boolean;
  maxLen: number | null;
  /** Texto (campo de texto e suspensa). */
  text: string;
  /** Valores escolhidos (lista). */
  values: string[];
  /** Estado ligado (caixa e opção); `null` desligado. */
  state: string | null;
  options: { value: string; label: string }[];
  /** Corpo do texto em pontos; 0 ajusta ao campo. */
  size: number;
  color: PdfRgb | null;
  /** 0 esquerda, 1 centro, 2 direita. */
  align: number;
  widgets: PdfFieldWidget[];
}

/** Estado da edição. `rev` muda a cada versão mostrada: as imagens das
 *  páginas devem ser pedidas de novo. */
export interface PdfEdit {
  rev: number;
  pages: { w: number; h: number }[];
  canUndo: boolean;
  canRedo: boolean;
  modified: boolean;
}

/** Anotação já gravada na página (spec 37 R11, R13). `index` é a posição na
 *  lista da página usada por `replaceAnnotation`/`deleteAnnotation`; `kind`
 *  vem quando o Papeo sabe refazê-la (sem ele, só excluir). */
export interface PdfPageAnnotation {
  index: number;
  /** `/Subtype` do PDF: `Highlight`, `Text`, `FreeText`, `Stamp`… */
  subtype: string;
  rect: PdfRect;
  color: PdfRgb | null;
  text: string;
  author: string;
  kind: PdfAnnotKind | null;
}

/** Gravação concluída: arquivo que a janela passa a editar. */
export interface PdfSaved {
  path: string;
  title: string;
  edit: PdfEdit;
}

/** Retângulo `[x0, y0, x1, y1]` em pontos, origem no topo, no referencial das
 *  páginas de `pdf_meta` (já com /Rotate, antes do girar da visualização). */
export type PdfRect = [number, number, number, number];

/** Texto de uma página: palavras em ordem lógica; `lines[i]` cobre `words[from..to)`. */
export interface PdfText {
  words: { t: string; r: PdfRect }[];
  lines: { from: number; to: number; rtl: boolean }[];
}

/** Um lote de busca: resultados (cada um pode ter vários retângulos) e a
 *  próxima página a buscar (`null` no fim). Erros: `queryTooLong`. */
export interface PdfFind {
  hits: { page: number; rects: PdfRect[] }[];
  next: number | null;
}

export interface PdfOutlineItem {
  title: string;
  /** Base 0; `null` quando o marcador não leva a uma página. */
  page: number | null;
  children: PdfOutlineItem[];
}

/** Link da página: `page` (base 0) se interno, `uri` (http/https/mailto) se externo. */
export interface PdfLink {
  r: PdfRect;
  page?: number | null;
  uri?: string | null;
}

export const pdfApi = {
  meta: () => invoke<PdfMeta>("pdf_meta"),
  /** Fecha a janela. Com alterações não salvas e sem `discard`, emite
   *  `PDF_ASK_CLOSE` em vez de fechar. */
  close: (discard?: boolean) => invoke<void>("pdf_close", { discard: discard ?? null }),
  text: (page: number) => invoke<PdfText>("pdf_text", { page }),
  find: (query: string, from: number) => invoke<PdfFind>("pdf_find", { query, from }),
  outline: () => invoke<PdfOutlineItem[]>("pdf_outline"),
  links: (page: number) => invoke<PdfLink[]>("pdf_links", { page }),
  /** Abre o link externo `index` de `links(page)` (o backend relê os links). */
  openLink: (page: number, index: number) => invoke<void>("pdf_open_link", { page, index }),
  /** Guarda a página (base 0) e o zoom do arquivo (R9). */
  position: (page: number, zoom: number) => invoke<void>("pdf_position", { page, zoom }),
  /** Imprime a janela (a visão de impressão já montada, R6). */
  print: () => invoke<void>("pdf_print"),
  /** "Salvar uma cópia": caminho salvo, `null` se a pessoa cancelar. */
  saveCopy: () => invoke<string | null>("pdf_save_copy"),
  /** Senha de abertura da janela bloqueada (spec 46 R1–R3). Erros:
   *  `wrongPassword`, `encryptedUnsupported`, `locked`, `crashed`. */
  unlock: (password: string) => invoke<void>("pdf_unlock", { password }),
  /** "Desbloquear permissões…" (R9). Erros: `wrongPassword`, `notOwner`. */
  unlockOwner: (password: string) => invoke<void>("pdf_unlock_owner", { password }),
  /** Aplica uma alteração (spec 37). Erros: `perm<Bit>` (o `/P` não deixa,
   *  spec 46 R8), `editUnsupported`, `charset`, `pageOutOfRange`, `annotOutOfRange`,
   *  `formField`, `fieldNotFound`, `fieldReadOnly`, `badEdit`, `editVerify`,
   *  `textLocked`, `locked`; a lista não muda. */
  edit: (op: PdfOp) => invoke<PdfEdit>("pdf_edit", { op }),
  undo: () => invoke<PdfEdit>("pdf_undo"),
  redo: () => invoke<PdfEdit>("pdf_redo"),
  /** Salva no próprio arquivo (R2). Erros: `changedOnDisk` (repetir com
   *  `force` para sobrescrever, R6), `needsSaveAs` (anexo, R7), `locked`. */
  save: (force?: boolean) => invoke<PdfSaved>("pdf_save", { force: force ?? null }),
  /** "Salvar como": `null` se a pessoa cancelar. Erros: `exists`,
   *  `openElsewhere`, `locked`, `ownerRequired`. Com `flatten` (R16), grava
   *  uma cópia com o formulário achatado e a janela continua no documento
   *  dela. `protect`: proteção da cópia (spec 46 R15; sem, a do original). */
  saveAs: (flatten?: boolean, protect?: PdfProtect) =>
    invoke<PdfSaved | null>("pdf_save_as", { flatten: flatten ?? null, protect: protect ?? null }),
  /** A pessoa cancelou a pergunta de fechar: a saída do app para. */
  cancelClose: () => invoke<void>("pdf_cancel_close"),
  /** Anotações da página como ela está agora (com as alterações). */
  annots: (page: number) => invoke<PdfPageAnnotation[]>("pdf_annots", { page }),
  /** Campos de formulário da página como ela está agora (R14). */
  fields: (page: number) => invoke<PdfFormField[]>("pdf_fields", { page }),
  /** Trechos de texto da página para trocar ou cobrir (R21, R22). */
  textRuns: (page: number) => invoke<PdfTextRun[]>("pdf_text_runs", { page }),
  /** "Inserir de outro PDF" (R25): diálogo do sistema; as páginas do arquivo
   *  entram a partir de `at`. `null` se a pessoa cancelar. Arquivo com
   *  senha (spec 46 R20): `sourceEncrypted`/`sourceWrongPassword`, e a
   *  chamada com `password` usa o mesmo arquivo. Erros: `notPdf`,
   *  `pdfTooLarge`, `corrupt`, `sourceTooLarge` e os de `edit`. */
  insertFrom: (at: number, password?: string) =>
    invoke<PdfEdit | null>("pdf_insert_from", { at, password: password ?? null }),
  /** "Extrair páginas" (R25): diálogo do sistema; devolve o caminho gravado
   *  ou `null` se a pessoa cancelar. Erros: `exists`, `openElsewhere`,
   *  `pageOutOfRange`, `locked` e os de `edit`. */
  extract: (pages: number[], protect?: PdfProtect) =>
    invoke<string | null>("pdf_extract", { pages, protect: protect ?? null }),
  /** Autor padrão das anotações: `null` se ainda não foi perguntado (R12). */
  author: () => invoke<string | null>("pdf_author"),
  /** Guarda o autor padrão; devolve o nome como ficou (limpo). */
  setAuthor: (name: string) => invoke<string>("pdf_set_author", { name }),
  /** Assinaturas guardadas neste computador (R18), a mais nova primeiro. */
  signatures: () => invoke<PdfSignature[]>("pdf_signatures"),
  /** Guarda uma assinatura; devolve a lista. Erros: `full` (5 guardadas),
   *  `badSignature`, `signatureTooLarge`, `signaturesUnreadable` (a lista
   *  guardada não abre; nada é gravado por cima), `locked`. */
  saveSignature: (mark: PdfMark) => invoke<PdfSignature[]>("pdf_signature_save", { mark }),
  /** Exclui uma assinatura; `null` apaga todas (também a lista que não abre). */
  deleteSignature: (id: string | null) => invoke<PdfSignature[]>("pdf_signature_delete", { id }),
};

/** Fechar com alterações não salvas: perguntar Salvar / Não salvar / Cancelar. */
export const PDF_ASK_CLOSE = "pdf-ask-close";

/** O trabalhador do PDF caiu: payload `crashed` | `timeout` | `memory`. */
export const PDF_WORKER_FAILED = "pdf-worker-failed";

/** O app bloqueou: apagar o que foi digitado nos campos de senha (spec 46 R24). */
export const PDF_LOCKED = "pdf-locked";

// ---- Documentos de texto (spec 50) ----

/** O documento é sempre o da janela que chama; nenhum comando recebe
 *  caminho. Erros vêm como código (`badEdit:…`, `changedOnDisk`, `locked`…):
 *  `sheetError` traduz. */
export const writerApi = {
  meta: () => invoke<WriterMeta>("writer_meta"),
  /** O documento como foi aberto (o modelo da tela). */
  doc: () => invoke<DocOut>("writer_doc"),
  /** Bytes de uma imagem do documento ou inserida na sessão (`new:<n>`). */
  image: (part: string) => invoke<ArrayBuffer>("writer_image", { part }),
  /** Abre o link `index` de `DocOut.links` no navegador (só http, https e mailto, R21). */
  openLink: (index: number) => invoke<void>("writer_open_link", { index }),
  /** Sai do modo leitura do anexo (R19). */
  edit: () => invoke<void>("writer_edit"),
  /** Anexo visto: copia para os downloads; devolve o caminho. */
  saveDownload: () => invoke<string>("writer_save_download"),
  /** Anexo visto: salva nos downloads e abre no programa do sistema. */
  openApp: () => invoke<void>("writer_open_app"),
  /** Guarda a edição atual (R10). Inválida: `badEdit:<motivo>`, nada muda. */
  apply: (body: BlockIn[]) => invoke<void>("writer_apply", { body }),
  /** Escolhe uma imagem no disco (R9); `null` se a pessoa cancelar. Erros:
   *  `notImage` (não é PNG, JPEG nem GIF), `imageTooLarge` (mais de 20 MB). */
  pickImage: () => invoke<PickedImage | null>("writer_pick_image"),
  /** Famílias de fontes instaladas (R5), em ordem alfabética. */
  fonts: () => invoke<string[]>("writer_fonts"),
  /** Salva (R15); `null` se a pessoa cancelar o diálogo. Erro
   *  `changedOnDisk`: repetir com `force` para sobrescrever (R17). */
  save: (force?: boolean) => invoke<string | null>("writer_save", { force: force ?? null }),
  saveAs: () => invoke<string | null>("writer_save_as"),
  /** Exporta o documento como está em PDF paginado (R18); devolve o caminho
   *  ou `null` se a pessoa cancelar. Erro `pdfFont`: uma fonte não foi. */
  exportPdf: () => invoke<string | null>("writer_export_pdf"),
  /** Abre no leitor o último PDF exportado por esta janela. */
  openExport: () => invoke<void>("writer_open_export"),
  /** Imprimir (R18): o mesmo PDF, aberto no leitor para imprimir. */
  print: () => invoke<void>("writer_print"),
  /** Fecha a janela. Com mudanças e sem `discard`, emite `WRITER_ASK_CLOSE`. */
  close: (discard?: boolean) => invoke<void>("writer_close", { discard: discard ?? null }),
  /** A pessoa cancelou a pergunta de fechar: a saída do app para. */
  cancelClose: () => invoke<void>("writer_cancel_close"),
};

/** Fechar com alterações não salvas: perguntar Salvar / Não salvar / Cancelar (R16). */
export const WRITER_ASK_CLOSE = "writer-ask-close";
