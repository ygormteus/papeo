// Simula o backend no navegador comum (`pnpm dev` fora do Tauri) para
// desenvolver a interface sem o app nativo. Nunca entra no app empacotado.
// Mantém os mesmos padrões do backend (URLs, nomes numerados, validações).
import { fingerprint, type Item, type AccountScope } from "./communication/records";
import { destination, isChannel, networks } from "./social";
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import notes020 from "../../release-notes/0.2.0.md?raw";
import {
  type MailAddr,
  EMPTY_SNAPSHOT,
  type CloudEntry,
  type Contact,
  type DownloadEntry,
  type Mode,
  type Organizer,
  type ServiceView,
  type Settings,
  type Snapshot,
  type TalkKept,
  type TalkLabel,
  type Task,
  type UsageView,
} from "./api";
import { addDays, dateKey, groupOf, startOfDay } from "./tasks";
import { createSheetMock } from "./sheet/mock";
import { createPdfMock } from "./pdf/mock";
import { createWriterMock } from "./writer/mock";
import { createWaMock } from "./whatsapp/mock";
import { SPLIT_MAX_PANES, equalRatios, fitRatios, isCollapsed, sideDir, type SplitDir, type SplitSide } from "./splitLayout";

const DEFAULT_URL: Record<string, string> = {
  whatsapp: "https://web.whatsapp.com/",
  telegram: "https://web.telegram.org/a/",
  discord: "https://discord.com/app",
  gmail: "https://mail.google.com/mail/u/0/",
  outlook: "https://outlook.live.com/mail/",
  slack: "https://app.slack.com/client",
  teams: "https://teams.microsoft.com/v2/",
};
const DEFAULT_NAME: Record<string, string> = {
  whatsapp: "WhatsApp",
  telegram: "Telegram",
  discord: "Discord",
  gmail: "Gmail",
  outlook: "Outlook",
  slack: "Slack",
  teams: "Teams",
  nextcloud: "Nextcloud Talk",
};
const MB = 1024 ** 2;

export function installDevMock() {
  const talkChanges = new Map<string,string|null>();
  const services: ServiceView[] = [
    mk("svc-a", "whatsapp", "WhatsApp", DEFAULT_URL.whatsapp, true, 3),
    mk("svc-b", "telegram", "Telegram", DEFAULT_URL.telegram, false, 0),
  ];
  services[0].idleMinutes = 24;
  let settings: Settings = structuredClone(EMPTY_SNAPSHOT.settings);
  // `?demo`: dados fictícios para as capturas de tela do README.
  if (new URLSearchParams(location.search).has("demo")) {
    services.splice(
      0,
      services.length,
      mk("svc-a", "whatsapp", "Pessoal", DEFAULT_URL.whatsapp, true, 4),
      mk("svc-c", "whatsapp", "Trabalho", DEFAULT_URL.whatsapp, true, 12),
      mk("svc-b", "telegram", "Telegram", DEFAULT_URL.telegram, false, 0),
      mk("svc-d", "gmail", "Gmail", DEFAULT_URL.gmail, true, 7),
      Object.assign(mk("svc-e", "email", "E-mail da loja", "https://webmail.exemplo.com.br/", true, 2), { idleMinutes: 2 }),
    );
    Object.assign(services[0], { emoji: "🏠", color: "#16a34a", idleMinutes: 24 });
    Object.assign(services[3], { chat: "Proposta de orçamento — novembro", idleMinutes: 5 });
    Object.assign(services[1], { emoji: "💼", color: "#2563eb", idleMinutes: 3 });
    // E-mail no leitor do Papeo (IMAP) e Talk pela API (specs 09 e 29).
    Object.assign(services[3], {
      chat: null,
      mail: { host: "imap.gmail.com", port: 993, user: "voce@exemplo.com", sleepSite: true },
      mailStatus: { state: "ok" },
    });
    const interrupted = ["waInterrompido", "waIndisponivel", "waLimpezaPendente"].some((key) => new URLSearchParams(location.search).has(key));
    services.push(
      Object.assign(mk("svc-f", "nextcloud", "Talk da empresa", "https://nuvem.exemplo.com.br/apps/spreed", true, 2), {
        talk: { server: "https://nuvem.exemplo.com.br", user: "voce", uid: "voce" },
        mailStatus: { state: "ok" },
        context: undefined,
      }),
      // Nextcloud com o Talk pelo site e os arquivos ainda sem conexão (spec 51, P2).
      Object.assign(mk("svc-g", "nextcloud", "Nuvem pessoal", "https://casa.exemplo.com.br/apps/spreed", false, 0), {
        context: undefined,
      }),
      // WhatsApp pelo leitor do Papeo, já vinculado (spec 52).
      Object.assign(mk("svc-h", "whatsapp", "WhatsApp leve", DEFAULT_URL.whatsapp, false, interrupted ? 0 : 3), {
        whatsappReader: true,
        mailStatus: { state: interrupted ? "noPassword" : "ok" },
        context: undefined,
      }),
    );
    if (new URLSearchParams(location.search).has("central")) {
      services.push(...["contato", "offline"].map((name, n) => Object.assign(
        mk("svc-hub" + n, "email", "Equipe", "https://webmail.example.org/", false, n ? 0 : 1),
        { mail: { host: "imap.example.org", port: 993, user: name+"@example.org", sleepSite: true },
          mailStatus: { state: n ? "offline" as const : "ok" as const } },
      )));
      services.push(mk("svc-dc", "discord", "Discord", DEFAULT_URL.discord, true, 0));
    }
    // `?modos`: contas marcadas como trabalho/pessoal.
    if (new URLSearchParams(location.search).has("modos")) {
      services[0].context = "personal";
      services[1].context = "work";
      services[3].context = "work";
      services[4].context = "work";
    }
    settings.updates.noticeSeen = true;
    // `?perguntar-auto`: quem já usava o Papeo ainda não respondeu se quer a
    // instalação sozinha (spec 10, R9); `?auto`: já ligada.
    settings.updates.autoAsked = !new URLSearchParams(location.search).has("perguntar-auto");
    settings.updates.auto = new URLSearchParams(location.search).has("auto");
    // `?diagnostico`: o campo de texto do WhatsApp sumiu (modo ligado).
    if (new URLSearchParams(location.search).has("diagnostico")) {
      settings.diagnostics = true;
      services[0].probes = [
        { probe: "list", state: "found" },
        { probe: "search", state: "found" },
        { probe: "header", state: "found" },
        { probe: "composer", state: "broken" },
      ];
      services[3].probes = [
        { probe: "inbox", state: "found" },
        { probe: "subject", state: "unknown" },
      ];
    }
    // `?alertas`: uma conta fora do ar e outra travada.
    if (new URLSearchParams(location.search).has("alertas")) {
      services[0].status = "loggedOut";
      services[1].status = "unresponsive";
      services[4].url = "http://webmail.exemplo.com.br/";
    }
  }
  let autostart = false;
  let locked = false;
  // `?semhello`: computador sem autenticação do sistema (usa o PIN do Papeo).
  const systemAuth = !new URLSearchParams(location.search).has("semhello");
  let pin: string | null = null;
  let orphans = 2;
  // `?update`: versão nova disponível; `?v=0.2.0`: simula o app já atualizado.
  const params = new URLSearchParams(location.search);
  const appVersion = params.get("v") ?? "0.1.0";
  // A versão "nova" é sempre a seguinte à instalada (com `?v=0.9.0`, a 0.10.0),
  // para o histórico do "O que mudou" ficar coerente; as notas são as da 0.2.0.
  const [maj, min] = appVersion.split(".").map(Number);
  const nextVersion = `${maj}.${min + 1}.0`;
  let update: Snapshot["update"] = params.has("update")
    ? { state: "available", version: nextVersion, notes: notes020 }
    : { state: "idle" };
  // `?abrir=svc-d`: começa com a conta aberta; `?dividida`: e-mail e Talk lado a lado;
  // `?dividida=linhas`: um sobre o outro; `?dividida=3`: e-mail, Talk e WhatsApp (spec 44).
  let active: string | null = params.get("abrir");
  // O último rascunho de e-mail guardado pedia confirmação de entrega
  // (spec 61): volta ao abrir um rascunho.
  let draftDelivery = false;
  let draftRemind: number | null = null;
  // Etiquetas do Talk (spec 60). `?etiquetas-talk` já traz três: uma numa
  // mensagem antiga da conversa, uma de conversa que saiu da lista e uma
  // de mensagem apagada (estas duas mostram a cópia).
  let talkLabels: TalkLabel[] = params.has("etiquetas-talk")
    ? [
        { room: "equipe01", roomName: "Equipe", name: "ISS", note: "pagar dia 10", at: Math.floor(Date.now() / 1000) - 86400, msg: { id: 2, author: "Você", own: true, time: Math.floor(Date.now() / 1000) - 896, text: "Bom dia, @Bia", files: [], deleted: false } },
        { room: "saiu0001", roomName: "Projeto antigo", name: "Folha de pagamento", note: "", at: Math.floor(Date.now() / 1000) - 3 * 86400, msg: { id: 41, author: "Dani", own: false, time: Math.floor(Date.now() / 1000) - 9 * 86400, text: "Segue a folha de novembro.", files: ["folha-novembro.pdf"], deleted: false } },
        { room: "carlos01", roomName: "Carlos Lima", name: "ISS", note: "", at: Math.floor(Date.now() / 1000) - 5 * 86400, msg: { id: 5, author: "Carlos Lima", own: false, time: Math.floor(Date.now() / 1000) - 6 * 86400, text: "", files: [], deleted: true } },
      ]
    : [];
  const talkLabelList = () => [...talkLabels].reverse().sort((a, b) => b.at - a.at).map((l) => ({ ...l, msg: { ...l.msg } }));
  const splitParam = params.get("dividida");
  let split: { dir: SplitDir; panes: string[]; ratios: number[] } | null =
    splitParam === null
      ? null
      : splitParam === "3"
        ? { dir: "columns", panes: ["svc-d", "svc-f", "svc-a"], ratios: equalRatios(3) }
        : { dir: splitParam === "linhas" ? "rows" : "columns", panes: ["svc-d", "svc-f"], ratios: [0.55] };
  if (split) active = split.panes[0];
  let area = { width: 1020, height: 764 };
  // A conta sai da tela: só o painel dela sai (spec 44, R11).
  const leaveSplit = (id: string) => {
    if (!split) return;
    const i = split.panes.indexOf(id);
    if (i < 0) return;
    const shares = [...split.ratios, 1].map((r, k, all) => r - (k ? all[k - 1] : 0));
    shares.splice(i, 1);
    split.panes.splice(i, 1);
    const total = shares.reduce((a, b) => a + b, 0);
    let acc = 0;
    split.ratios = fitRatios(shares.slice(0, -1).map((x) => (acc += x / total)), split.panes.length);
    const next = split.panes[Math.min(i, split.panes.length - 1)];
    if (split.panes.length < 2) split = null;
    if (active === id) active = next;
  };
  // `?uso`: tempo de uso ligado, com alguns dias de exemplo (spec 33).
  let usage: UsageView = { today: [], week: [] };
  if (params.has("uso")) {
    settings.usageTracking = true;
    const ids = services.map((s) => s.id);
    usage = {
      today: ids.slice(0, 3).map((id, i) => ({ id, secs: [4680, 1500, 300][i] })),
      week: ids.map((id, i) => ({ id, secs: [26100, 15300, 7800, 2400, 600][i] ?? 60 })),
    };
  }
  const minutesAgo = (m: number) => Math.round(Date.now() / 1000 - m * 60);
  const msg = (body: string, ago: number, mine = false) => ({ body, at: minutesAgo(ago), mine });
  const chat = (serviceId: string, title: string, messages: Snapshot["recent"][number]["messages"], open?: string) => {
    const lastIn = [...messages].reverse().find((m) => !m.mine);
    return {
      serviceId,
      title,
      chat: title,
      open,
      body: lastIn && !messages[messages.length - 1].mine ? lastIn.body : "",
      at: messages[messages.length - 1].at,
      messages,
      canReply: !serviceId.endsWith("x"),
      unread: !messages[messages.length - 1].mine && title !== "Grupo da família",
    };
  };
  const recent: Snapshot["recent"] = [
    chat("svc-a", "Ana Souza", [
      msg("Oi! Tudo certo pra hoje?", 9),
      msg("Tudo sim 😊", 8, true),
      msg("Chego às 19h, beleza?", 2),
    ]),
    chat("svc-c", "Equipe Vendas", [
      msg("Carlos: Enviei a proposta revisada", 12),
      msg("Marina: Proposta aprovada! 🎉", 6),
    ]),
    chat("svc-b", "Grupo da família", [msg("Mãe: Foto", 15)]),
    // Talk pela API (spec 43): duas salas "Equipe", separadas pelo token.
    chat("svc-f", "Equipe", [msg("Bia: Subi o relatório", 4)], "talk:equipe01"),
    chat("svc-f", "Equipe", [msg("Rui: Reunião às 15h?", 20)], "talk:equipe02"),
  ];
  const sendReply = (id: string, title: string, text: string, open?: string) => {
    const i = recent.findIndex((c) => c.serviceId === id && (open ? c.open === open : c.chat === title));
    if (i < 0) throw "Conversa não encontrada.";
    if (/erro/i.test(text)) throw "Não encontrei essa conversa. Abra a conversa para responder.";
    const [c] = recent.splice(i, 1);
    c.messages = [...c.messages, msg(text, 0, true)].slice(-6);
    c.at = minutesAgo(0);
    c.body = "";
    c.unread = false;
    recent.unshift(c);
  };
  const downloads: DownloadEntry[] = [
    { id: 1, serviceId: "svc-a", fileName: "orçamento-2026.pdf", state: "done", at: 0 },
    { id: 2, serviceId: "svc-a", fileName: "foto-praia.jpg", state: "downloading", at: 0 },
  ];

  // Tarefas e anotações (`?demo` traz exemplos).
  const org: Organizer = { tasks: [], contacts: [] };
  const hex = () => Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join("");
  const ms = () => Date.now();
  const contactFor = (serviceId: string, chat: string): string => {
    const s = services.find((x) => x.id === serviceId);
    if (!s) throw "Serviço não encontrado.";
    let c = org.contacts.find((x) => x.serviceId === serviceId && x.chat === chat);
    if (!c) {
      c = { id: hex(), serviceId, serviceKind: s.kind, serviceName: s.name, chat, note: "", updatedAt: ms() };
      org.contacts.push(c);
    }
    return c.id;
  };
  const addTask = (extra: Partial<Task> & { text: string }) => {
    const t: Task = { id: hex(), done: false, createdAt: ms(), updatedAt: ms(), ...extra };
    org.tasks.push(t);
    return t;
  };
  if (new URLSearchParams(location.search).has("demo")) {
    const today = new Date();
    const at = (d: Date, h: number, m = 0) => {
      const x = new Date(d);
      x.setHours(h, m, 0, 0);
      return Math.floor(x.getTime() / 1000);
    };
    const ana = contactFor("svc-a", "Ana Souza");
    const vendas = contactFor("svc-c", "Equipe Vendas");
    (org.contacts.find((c) => c.id === ana) as Contact).note =
      "Prefere falar à tarde.\nPediu orçamento do jardim em novembro.";
    addTask({ text: "Retornar orçamento do jardim", contact: ana, remindAt: at(today, 17, 30) });
    addTask({ text: "Mandar contrato assinado", contact: vendas, due: dateKey(addDays(startOfDay(today), -1)) });
    addTask({ text: "Pagar o contador", due: dateKey(addDays(startOfDay(today), 2)) });
    addTask({ text: "Ligar para a Ana sobre a entrega", contact: ana, remindAt: at(addDays(today, 1), 9) });
    addTask({ text: "Comprar presente da Marina" });
    addTask({ text: "Enviar relatório semanal", remindAt: at(addDays(today, 2), 10), repeat: "weekly" });
    addTask({ text: "Enviar fotos da obra", contact: ana, done: true, doneAt: Math.floor(ms() / 1000) });
    services[0].chat = "Ana Souza";
  }
  const visible = (): Organizer => structuredClone(org);
  // Sincronização (`?semsync`: versão sem o acesso ao Google).
  const sync = {
    available: !new URLSearchParams(location.search).has("semsync"),
    signedIn: false,
    connected: false,
    needsPassphrase: null as "create" | "enter" | null,
    running: false,
    lastSync: null as number | null,
    error: null as string | null,
    deviceName: "MacBook de Ana",
    devices: 0,
  };
  const syncState = () => ({ ...sync });
  const taskById = (id: unknown) => {
    const t = org.tasks.find((x) => x.id === id);
    if (!t) throw "Tarefa não encontrada.";
    return t;
  };
  const counts = () => {
    const d = new Date();
    let overdue = 0;
    let today = 0;
    for (const t of org.tasks) {
      const g = groupOf(t, d);
      if (g === "overdue") overdue++;
      if (g === "today") today++;
    }
    return { overdue, today };
  };

  const now = () => Date.now() / 1000;
  // Versão do estado (como `Snapshot::rev` no app).
  let rev = 0;
  // Modos (mesmas regras de `papeo_core::Settings::current_mode`).
  let manual: { mode: Mode; scheduled: Mode } | null = null;
  const scheduledMode = (): Mode => {
    if (settings.mode !== "auto") return settings.mode;
    const { days, start, end } = settings.workHours;
    const d = new Date();
    const minute = d.getHours() * 60 + d.getMinutes();
    const day = d.getDay();
    const work =
      start === end
        ? false
        : start < end
          ? days.includes(day) && minute >= start && minute < end
          : (days.includes(day) && minute >= start) || (days.includes((day + 6) % 7) && minute < end);
    return work ? "work" : "personal";
  };
  const currentMode = (): Mode => {
    const scheduled = scheduledMode();
    return settings.mode === "auto" && manual?.scheduled === scheduled ? manual.mode : scheduled;
  };
  const inMode = (s: ServiceView, mode: Mode) => mode === "all" || !s.context || s.context === mode;
  // Leitor de e-mail simulado: contas que pediram o site e a caixa de exemplo.
  const siteView = new Set<string>();
  const mailSetup = new Set<string>();
  const usesReader = (s: ServiceView) =>
    !siteView.has(s.id) && (!!s.mail || (!!s.talk && !s.talk.site) || !!s.whatsappReader || mailSetup.has(s.id));
  const mailbox = mockMailbox();
  const autoBackup: import("./api").AutoBackup = { dir: null, last: 0, error: null };
  // Geração (UIDVALIDITY) de cada pasta. `papeoMockRecreate("INBOX")` no
  // console simula a pasta recriada no servidor: ações da lista antiga
  // recebem o erro de geração, como o backend devolve.
  const gens = new Map<string, number>();
  const gen = (folder: unknown) => gens.get(String(folder)) ?? 1;
  (window as unknown as { papeoMockRecreate: (f: string) => void }).papeoMockRecreate = (f) =>
    gens.set(f, gen(f) + 1);
  // Clique num aviso de e-mail novo: `papeoMockReveal(id, assunto, uid,
  // geração)` emite o mesmo evento do backend (geração omitida: a atual da
  // Caixa de Entrada).
  (window as unknown as { papeoMockReveal: (id: string, query: string, uid: number, validity?: number | null) => void }).papeoMockReveal = (
    id,
    query,
    uid,
    validity,
  ) => void emit("papeo://mail-reveal", { id, query, uid, validity: validity === undefined ? gen("INBOX") : validity });
  // Ler sem rede (spec 42): `papeoMockOffline()` no console simula a queda
  // da conexão (`papeoMockOffline(false)` volta); as abertas com a opção
  // ligada ficam guardadas e abrem sem rede.
  type MockMessage = import("./api").MailMessage;
  let mockOffline = false;
  (window as unknown as { papeoMockOffline: (on?: boolean) => void }).papeoMockOffline = (on = true) => {
    mockOffline = on;
  };
  const OFFLINE = "papeo-offline:Sem conexão com o servidor; tentando de novo.";
  const needNet = () => {
    if (mockOffline) throw OFFLINE;
  };
  const kept = new Map<string, { folder: string; validity: number; savedAt: number; view: MockMessage; atts: number[] }>();
  const keptKey = (folder: unknown, uid: unknown) => `${String(folder)}\u0000${Number(uid)}`;
  const keep = (folder: string, view: MockMessage, maxAttachment: number) => {
    if (!settings.mailOffline) return;
    const atts = view.attachments.filter((a) => a.size <= maxAttachment).map((a) => a.index);
    kept.set(keptKey(folder, view.uid), { folder, validity: gen(folder), savedAt: Math.floor(Date.now() / 1000), view: structuredClone(view), atts });
  };
  const marked = (folder: unknown, view: MockMessage): MockMessage => {
    const k = kept.get(keptKey(folder, view.uid));
    return { ...view, attachments: view.attachments.map((a) => ({ ...a, stored: !!k?.atts.includes(a.index) })) };
  };
  /** Anexo guardado: abre sem rede; senão, precisa dela. */
  const attachmentNet = (args: Record<string, unknown>, indices: number[]) => {
    const k = kept.get(keptKey(args.folder, args.uid));
    if (indices.every((i) => k?.atts.includes(i))) return;
    needNet();
  };
  const checkGen = (args: Record<string, unknown>) => {
    if ((args.validity ?? null) !== gen(args.folder)) throw "papeo-stale:A pasta mudou no servidor; a lista foi atualizada.";
  };
  let mailView: { owner: AccountScope; automatic: boolean; seq: number; printing: boolean } | null = null;
  function refreshMailView() {
    if (!mailView) return;
    const s = services.find((s) => s.id === mailView?.owner.id);
    if (!s?.mail || fingerprint(s) !== JSON.stringify(mailView.owner)) {
      mailView = null;
    } else if (locked || !usesReader(s) || !inMode(s, currentMode())) {
      mailView.automatic = false;
      mailView.printing = false;
    }
  }
  const snap = (): Snapshot => {
    refreshMailView();
    const mode = currentMode();
    const list = structuredClone(services).map((s) => ({
      ...s,
      inMode: inMode(s, mode),
      reader: usesReader(s),
      talkGeneration: s.talk && !s.talk.site ? 1 : undefined,
    }));
    const hidden = new Set(list.filter((s) => !s.inMode).map((s) => s.id));
    return {
      rev: ++rev,
      mode,
      modeManual: settings.mode === "auto" && manual?.scheduled === scheduledMode(),
      tasks: locked ? { overdue: 0, today: 0 } : counts(),
      services: list,
      active,
      split: split && {
        ...structuredClone(split),
        collapsed: isCollapsed(split.dir, split.panes.length, split.dir === "columns" ? area.width : area.height),
      },
      totalUnread: list.filter((s) => s.inMode).reduce((n, s) => n + s.unread, 0),
      settings: structuredClone(settings),
      dndActive: (settings.dndUntil ?? 0) > now(),
      autostart,
      downloads: structuredClone(downloads),
      downloadsDir: settings.downloadsDir ?? "/Users/voce/Downloads",
      locked,
      lockAvailable: pin !== null || systemAuth,
      lockMethod: pin !== null ? "pin" : systemAuth ? "system" : "none",
      systemAuth,
      update: structuredClone(update),
      appVersion,
      configProvisional: params.has("provisional"),
      recent:
        locked || settings.notificationPreview === "hidden"
          ? []
          : structuredClone(recent).filter((c) => !hidden.has(c.serviceId)),
      silenceSummary:
        locked || !silence
          ? null
          : settings.notificationPreview === "hidden"
            ? { ...silence, accounts: silence.accounts.map((a) => ({ ...a, chats: [] })) }
            : structuredClone(silence),
      // Idioma (spec 20): `?en` força inglês, `?pt` português; "system" segue o navegador.
      lang:
        settings.language === "system"
          ? (/^pt([-_]|$)/i.test(navigator.language) || new URLSearchParams(location.search).has("pt")) &&
            !new URLSearchParams(location.search).has("en")
            ? "pt"
            : "en"
          : settings.language,
    };
  };

  // `?silencio`: resumo de um não perturbe que acabou de terminar.
  let silence: import("./api").SilenceSummary | null = new URLSearchParams(location.search).has("silencio")
    ? {
        since: Math.floor(Date.now() / 1000) - 3 * 3600,
        until: Math.floor(Date.now() / 1000) - 120,
        total: 14,
        accounts: [
          { serviceId: services[0].id, count: 9, chats: ["Ana", "Família", "Grupo da obra", "Carlos", "Bia"] },
          { serviceId: services[1].id, count: 5, chats: ["Suporte"] },
        ],
      }
    : null;
  const held = new Map<string, ReturnType<typeof setTimeout>>();
  // Assinaturas formatadas (spec 22): fora do estado, como no backend.
  const signatureHtml = new Map<string, string>();
  const drafts = new Map<string, import("./api").MailDraft>();
  let unsentTaken = false;
  // Simula a espera do envio (spec 16); assunto com "falha" volta com erro.
  const startHold = (id: string, draft: import("./api").MailDraft) => {
    const holdId = Math.random().toString(16).slice(2).padEnd(24, "0").slice(0, 24);
    const secs = settings.mailUndoSecs;
    held.set(
      holdId,
      setTimeout(() => {
        held.delete(holdId);
        const fail = /falha/i.test(draft.subject);
        void emit("papeo://mail-send", {
          holdId,
          id,
          error: fail ? "O servidor recusou o envio (simulado)." : null,
          draft: fail ? draft : null,
          maybeSent: false,
        });
      }, secs * 1000),
    );
    drafts.set(holdId, draft);
    return { holdId, secs };
  };
  // Envio agendado (spec 41).
  type MockScheduled = { id: string; draft: import("./api").MailDraft; view: import("./api").MailScheduled };
  const scheduled: MockScheduled[] = [];
  if (new URLSearchParams(location.search).has("demo")) {
    const base = { cc: [], bcc: [], body: "Oi! Segue o combinado.", attachments: [] };
    const tomorrow8 = new Date();
    tomorrow8.setDate(tomorrow8.getDate() + 1);
    tomorrow8.setHours(8, 0, 0, 0);
    scheduled.push(
      { id: "svc-d", draft: { ...base, to: ["ana.souza@exemplo.com"], subject: "Relatório da semana" }, view: { schedId: "a1a1a1a1a1a1a1a1a1a1a1a1", subject: "Relatório da semana", to: ["ana.souza@exemplo.com"], at: Math.floor(tomorrow8.getTime() / 1000), state: "waiting", error: null } },
      { id: "svc-d", draft: { ...base, to: ["carlos@empresa.com.br"], subject: "Lembrete do pagamento" }, view: { schedId: "b2b2b2b2b2b2b2b2b2b2b2b2", subject: "Lembrete do pagamento", to: ["carlos@empresa.com.br"], at: Math.floor(Date.now() / 1000) - 3 * 3600, state: "late", error: null } },
      { id: "svc-d", draft: { ...base, to: ["financeiro@empresa.com.br"], subject: "Nota fiscal de novembro" }, view: { schedId: "c3c3c3c3c3c3c3c3c3c3c3c3", subject: "Nota fiscal de novembro", to: ["financeiro@empresa.com.br"], at: Math.floor(Date.now() / 1000) - 2 * 3600, state: "maybeSent", error: "Não deu para falar com o servidor de envio (smtp.exemplo.com): tempo esgotado" } },
    );
  }

  // Planilhas (spec 35): modelo em memória em `sheet/mock.ts`.
  const sheetMock = createSheetMock();
  const pdfMock = createPdfMock();
  const writerMock = createWriterMock();
  // WhatsApp no leitor (spec 52): a situação da conexão vira o `mailStatus`.
  const waMock = createWaMock(
    (id, state) => {
      const s = services.find((x) => x.id === id);
      if (!s) return;
      s.mailStatus = { state } as ServiceView["mailStatus"];
      if (state === "noPassword") s.unread = 0;
      void emit("papeo://state", snap());
    },
    () => ({ method: pin !== null ? "pin" : systemAuth ? "system" : "none", pin, locked }),
  );
  let recentDocs: import("./api").RecentDoc[] = [
    { path: "C:\Users\Ana\Documents\Orçamento 2026.xlsx", name: "Orçamento 2026.xlsx", dir: "C:\Users\Ana\Documents", at: Math.floor(Date.now() / 1000) - 600, exists: true, kind: "sheet" },
    { path: "C:\Users\Ana\Documents\Contrato.pdf", name: "Contrato.pdf", dir: "C:\Users\Ana\Documents", at: Math.floor(Date.now() / 1000) - 3600, exists: true, kind: "pdf" },
    { path: "C:\Users\Ana\Downloads\Relatório.xlsx", name: "Relatório.xlsx", dir: "C:\Users\Ana\Downloads", at: Math.floor(Date.now() / 1000) - 86400 * 3, exists: false, kind: "sheet" },
  ];


  // Arquivos do Nextcloud (spec 51): uma árvore de exemplo, sem servidor.
  const day = 86400;
  const now0 = Math.floor(Date.now() / 1000);
  const cloudTree: CloudEntry[] = [
    ["Documentos", true, 4_200_000, 2],
    ["Fotos", true, 9_800_000, 9],
    ["Equipe", true, 1_500_000, 1, { shared: true }],
    ["Plano 2027.xlsx", false, 48_000, 0.1, { favorite: true }],
    ["Contrato.pdf", false, 320_000, 3, { hasPreview: true }],
    ["Ata da reunião.docx", false, 21_000, 5],
    ["notas.txt", false, 900, 40],
    ["Documentos/Relatório anual.pdf", false, 2_100_000, 12, { hasPreview: true, shared: true }],
    ["Documentos/Orçamento.xlsx", false, 64_000, 1],
    ["Fotos/Praia.jpg", false, 3_400_000, 30, { hasPreview: true, favorite: true }],
    ["Fotos/Serra.jpg", false, 2_900_000, 31, { hasPreview: true }],
    ["Equipe/Cofre", true, 0, 60, { encrypted: true }],
    ["Equipe/Projetos", true, 1_500_000, 4],
    ["Equipe/Projetos/Cronograma.xlsx", false, 1_500_000, 4],
  ].map(([path, dir, size, age, extra], i) => ({
    path: path as string,
    name: (path as string).split("/").pop()!,
    dir: dir as boolean,
    size: size as number,
    modified: now0 - Math.round((age as number) * day),
    etag: `"e${i}"`,
    fileId: String(100 + i),
    mime: dir ? "httpd/unix-directory" : "",
    favorite: false,
    shared: false,
    hasPreview: false,
    encrypted: false,
    ...((extra as object) ?? {}),
  }));
  let nextFileId = 500;
  const cloudShares: { path: string; id: string; url: string; expiration: string | null; password: boolean; edit: boolean }[] = [];
  const cloudCancel = new Set<string>();
  const cloudItem = (path: string, dir: boolean, size: number): CloudEntry => ({
    path,
    name: path.split("/").pop()!,
    dir,
    size,
    modified: Math.floor(Date.now() / 1000),
    etag: `"n${nextFileId}"`,
    fileId: String(nextFileId++),
    mime: dir ? "httpd/unix-directory" : "",
    favorite: false,
    shared: false,
    hasPreview: false,
    encrypted: false,
  });
  const parentOf = (p: string) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "");
  let workState: string | null = null;
  let cloudRefused = new URLSearchParams(location.search).get("nuvem") === "recusado";
  const cloudMock = (cmd: string, args: Record<string, unknown>) => {
    const id = String(args.id ?? "");
    const svc = services.find((s) => s.id === id);
    const free = ["cloud_accounts", "cloud_login", "cloud_login_cancel", "cloud_pick", "cloud_transfer_cancel"];
    // Janelas do editor (`?nuvem=saved|failed|conflict`): cópia de trabalho de exemplo.
    // "Tentar de novo" envia por 2,5 s e termina salvo.
    if (cmd.startsWith("cloud_work_")) {
      workState ??= new URLSearchParams(location.search).get("nuvem");
      if (cmd === "cloud_work_retry" && workState) {
        workState = "sending";
        void emit("papeo://cloud-saved", {});
        setTimeout(() => {
          workState = "saved";
          void emit("papeo://cloud-saved", {});
        }, 2500);
      }
      if (cmd === "cloud_work_discard") console.info("devMock: cloud_work_discard");
      if (cmd !== "cloud_work_info") return undefined;
      return workState
        ? { account: "Nuvem pessoal", folder: "Documentos", name: "Orçamento.xlsx", state: workState, error: workState === "failed" ? "Sem conexão com o Nextcloud." : null }
        : null;
    }
    if (!free.includes(cmd) && !svc?.talk)
      throw "Conecte o Nextcloud para ver os arquivos.";
    const byPath = (p: unknown) => cloudTree.find((e) => e.path === p);
    switch (cmd) {
      case "cloud_accounts":
        return services
          .filter((s) => s.kind === "nextcloud")
          .map((s) => ({ id: s.id, name: s.name, connected: !!s.talk, site: !!s.talk?.site }));
      case "cloud_login":
        // O backend espera a aprovação no navegador; aqui, um instante.
        setTimeout(() => {
          cloudRefused = false;
          if (svc && !svc.talk) svc.talk = { server: "https://casa.exemplo.com.br", user: "voce", uid: "voce", site: true };
          void emit("papeo://talk-login", { id, ok: true, error: null });
        }, 800);
        return undefined;
      case "cloud_login_cancel":
        return undefined;
      case "cloud_logout":
        if (svc) svc.talk = null;
        return undefined;
      case "cloud_list": {
        // `?nuvem=recusado`: senha de app revogada no servidor (R3).
        if (cloudRefused) throw "papeo-auth:O Nextcloud recusou o acesso. Conecte de novo.";
        const path = String(args.path ?? "");
        if (path && !byPath(path)?.dir) throw "Este item não existe mais no Nextcloud.";
        return {
          path,
          entries: cloudTree.filter((e) => parentOf(e.path) === path),
          synced: path === "" || path.startsWith("Documentos"),
          truncated: false,
        };
      }
      case "cloud_favorites":
        return cloudTree.filter((e) => e.favorite);
      case "cloud_shared":
        return cloudTree.filter((e) => e.shared).map((e) => ({ ...e, path: e.name }));
      case "cloud_search": {
        const q = String(args.query ?? "").trim().toLowerCase();
        return q ? cloudTree.filter((e) => e.name.toLowerCase().includes(q)) : [];
      }
      case "cloud_thumb": {
        const hue = (Number(args.file) * 47) % 360;
        return `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="hsl(${hue},55%,62%)"/><circle cx="44" cy="20" r="8" fill="#fff8"/></svg>`)}`;
      }
      case "cloud_open": {
        const e = byPath(args.path);
        if (!e) throw "Este item não existe mais no Nextcloud.";
        if (e.name.endsWith(".txt")) return { how: "saved", path: "C:/Users/Ana/Downloads/" + e.name };
        return e.path.startsWith("Documentos") ? { how: "local" } : { how: "viewer" };
      }
      case "cloud_download":
        return "C:/Users/Ana/Downloads/" + String(args.path).split("/").pop();
      case "cloud_reveal":
        return undefined;
      case "cloud_pick":
        return ["C:/Users/Ana/Documents/Proposta.pdf", "C:/Users/Ana/Documents/Plano 2027.xlsx"];
      case "cloud_transfer_cancel":
        cloudCancel.add(String(args.transfer));
        return undefined;
      case "cloud_upload": {
        const name = String(args.path).split("/").pop()!;
        const folder = String(args.folder ?? "");
        const transfer = String(args.transfer);
        const target = (n: string) => (folder ? `${folder}/${n}` : n);
        let finalName = name;
        if (byPath(target(name))) {
          if (args.conflict === "ask") return { status: "exists", name, etag: byPath(target(name))!.etag };
          if (args.conflict === "keep") {
            const dot = name.lastIndexOf(".");
            for (let n = 2; byPath(target(finalName)); n++)
              finalName = dot > 0 ? `${name.slice(0, dot)} (${n})${name.slice(dot)}` : `${name} (${n})`;
          }
        }
        const total = 3_000_000;
        return new Promise((resolve, reject) => {
          let sent = 0;
          const tick = setInterval(() => {
            if (cloudCancel.delete(transfer)) {
              clearInterval(tick);
              reject("Envio cancelado.");
              return;
            }
            sent = Math.min(total, sent + 600_000);
            void emit("papeo://cloud-transfer", { transfer, sent, total });
            if (sent < total) return;
            clearInterval(tick);
            const path = target(finalName);
            const old = cloudTree.findIndex((e) => e.path === path);
            if (old >= 0) cloudTree.splice(old, 1);
            cloudTree.push(cloudItem(path, false, total));
            resolve({ status: "done", path });
          }, 250);
        });
      }
      case "cloud_mkdir": {
        const folder = String(args.folder ?? "");
        const path = folder ? `${folder}/${args.name}` : String(args.name);
        if (byPath(path)) throw "Já existe um item com esse nome nesta pasta.";
        cloudTree.push(cloudItem(path, true, 0));
        return path;
      }
      case "cloud_move": {
        const from = String(args.path);
        const folder = String(args.folder ?? "");
        const to = folder ? `${folder}/${args.name}` : String(args.name);
        if (folder === from || folder.startsWith(from + "/")) throw "Uma pasta não pode ir para dentro dela mesma.";
        if (to === from) return to;
        if (byPath(to)) throw "Já existe um item com esse nome nesta pasta.";
        const moved = cloudTree.filter((e) => e.path === from || e.path.startsWith(from + "/"));
        if (!moved.length) throw "Este item não existe mais no Nextcloud.";
        for (const e of moved) {
          const path = to + e.path.slice(from.length);
          const item = { ...e, path, name: path.split("/").pop()! };
          if (args.copy) cloudTree.push({ ...item, fileId: String(nextFileId++), shared: false });
          else Object.assign(e, item);
        }
        return to;
      }
      case "cloud_edit":
        return undefined;
      case "cloud_share_policy":
        return { enabled: true, passwordRequired: id === "svc-g", expireRequired: false, expireDays: null };
      case "cloud_share_list":
        return cloudShares.filter((x) => x.path === args.path).map(({ path: _p, ...x }) => x);
      case "cloud_share_create": {
        const share = {
          path: String(args.path),
          id: String(nextFileId++),
          url: `https://nuvem.exemplo.com.br/s/${Math.random().toString(36).slice(2, 10)}`,
          expiration: (args.expire as string | null) ?? null,
          password: !!args.password,
          edit: !!args.edit,
        };
        cloudShares.push(share);
        const { path: _p, ...out } = share;
        return out;
      }
      case "cloud_share_delete": {
        const i = cloudShares.findIndex((x) => x.id === args.share);
        if (i >= 0) cloudShares.splice(i, 1);
        return undefined;
      }
      case "cloud_share_room":
        return undefined;
      case "cloud_attach": {
        const e = byPath(args.path);
        if (!e || e.dir) throw "Escolha um arquivo.";
        if (e.size > Number(args.max)) throw `${e.name} não cabe no e-mail (os anexos passam de 25 MB). Use um link.`;
        return { name: e.name, mime: "application/octet-stream", data: btoa("x".repeat(Math.min(e.size, 3000))) };
      }
      case "cloud_delete": {
        const from = String(args.path);
        for (let i = cloudTree.length - 1; i >= 0; i--)
          if (cloudTree[i].path === from || cloudTree[i].path.startsWith(from + "/")) cloudTree.splice(i, 1);
        return undefined;
      }
    }
    throw `comando desconhecido: ${cmd}`;
  };

  const relays = new Map<string,import("./api").MailRelay>();
  const boards = new Map<string, Item[]>();
  let boardRevision = 0;
  let searchSession = 0;
  mockIPC((cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    const draftCommand = ["mail_send", "mail_send_later", "mail_schedule", "mail_save_draft"].includes(cmd);
    if (draftCommand || cmd === "mail_compose_window" ||
        ["mail_folders", "mail_cached", "mail_list", "mail_open", "mail_set_flag", "mail_move",
        "mail_delete", "mail_mark_all_read", "mail_open_draft", "mail_discard_draft", "mail_receipt",
        "mail_preview_attachment", "mail_save_attachment", "mail_save_attachments", "mail_forward_attachments",
        "mail_transcribe", "mail_view_window", "mail_scheduled", "mail_schedule_now",
        "mail_schedule_edit", "mail_schedule_cancel", "mail_search_folder", "mail_sender_check",
        "mail_sender_known", "mail_invitation_reply", "mail_apply_rules", "mail_invitation_calendar", "mail_folder_create",
        "mail_folder_rename", "mail_folder_delete", "mail_folder_empty"].includes(cmd)) {
      const start = draftCommand ? args.draft : cmd === "mail_compose_window" ? args.start : null;
      const scope = (start ? (start as {owner?: AccountScope}).owner : args.scope) as AccountScope | undefined;
      const current = services.find(s => s.id === scope?.id);
      if (locked || !current?.mail || !usesReader(current) || !inMode(current, currentMode())
          || (start && current.id !== args.id) || fingerprint(current) !== JSON.stringify(scope)) throw "Conta inválida.";
      args.id = current.id;
    }
    if (["talk_rooms", "talk_messages", "talk_change"].includes(cmd)) {
      const scope = args.scope as AccountScope | undefined;
      const current = services.find(s => s.id === scope?.id);
      if (locked || args.generation !== 1 || !current?.talk || current.talk.site || !usesReader(current)
        || !inMode(current, currentMode()) || fingerprint(current) !== JSON.stringify(scope)) throw "Conta inválida.";
      args.id = current.id;
    }
    if (cmd.startsWith("sheet_")) return sheetMock(cmd, args);
    if (cmd.startsWith("pdf_")) return pdfMock(cmd, args);
    if (cmd.startsWith("writer_")) return writerMock(cmd);
    if (cmd.startsWith("wa_") && cmd !== "wa_use_site") return waMock(cmd, payload instanceof Uint8Array ? payload : args);
    // Transcrição de áudio (spec 58): o estado dos modelos vive no mock do WhatsApp.
    if (cmd.startsWith("speech_")) return waMock(cmd, args);
    if (cmd === "docs_recent") return recentDocs;
    if (cmd.startsWith("cloud_")) return cloudMock(cmd, args);
    if (cmd === "docs_forget") {
      recentDocs = recentDocs.filter((d) => d.path !== args.path);
      emit("papeo://docs");
      return undefined;
    }
    if (cmd === "docs_clear") {
      recentDocs = [];
      emit("papeo://docs");
      return undefined;
    }
    if (cmd === "docs_reveal") return undefined;
    if (cmd === "docs_open") return undefined;
    const find = () => {
      const s = services.find((x) => x.id === args.id);
      if (!s) throw "Serviço não encontrado.";
      return s;
    };
    switch (cmd) {
      case "get_state":
        return snap();
      case "mail_relay": {
        const s = services.find((x) => x.id === (args.scope as AccountScope).id);
        if (locked || !s?.mail || s.mail.auth==="microsoft" || !inMode(s,currentMode()) || fingerprint(s) !== JSON.stringify(args.scope)) throw "Conta inválida.";
        const key = fingerprint(s);
        const p = args.action as import("./api").RelayAction;
        const auto = {host:s.mail.host.replace(/^imap[.]/,"smtp."),port:465,starttls:false,user:s.mail.user};
        if (p.kind === "automatic") relays.delete(key);
        if (p.kind === "save" || p.kind === "test") {
          if (p.relay && (!p.relay.host || (p.relay.port === 465 && p.relay.starttls) || (p.relay.port === 587 && !p.relay.starttls))) throw "Confira a porta SMTP.";
          if (p.relay && !p.password && JSON.stringify(p.relay) !== JSON.stringify(relays.get(key))) throw "Informe a senha.";
          if (p.kind === "save") relays.set(key,{...p.relay});
        }
        return {automatic:auto,custom:relays.get(key) ?? null};
      }
      case "central_workspace": {
        const scopes = args.scopes as AccountScope[];
        if (locked || scopes.length < 2 || scopes.length > 3 || new Set(scopes.map(s=>s.id)).size !== scopes.length ||
            scopes.some((v) => !services.some((s) => inMode(s,currentMode()) && !s.detached && fingerprint(s) === JSON.stringify(v)))) throw "Conta inválida.";
        active = scopes[0].id;
        split = {dir:args.vertical ? "rows" : "columns", panes:scopes.map((s) => s.id), ratios:scopes.slice(1).map((_,i) => (i+1)/scopes.length)};
        return snap();
      }
      case "central_review":
      case "central_open_chat": {
        const s = services.find((x) => x.id === (args.scope as AccountScope).id);
        if (locked || !s || !inMode(s,currentMode()) || fingerprint(s) !== JSON.stringify(args.scope)) throw "Conta inválida.";
        if (cmd === "central_review") return {
          scheduled:scheduled.filter((x) => x.id === s.id).map((x) => ({...x.view,to:[],error:null})),
          returned:s.id === "svc-d" && params.has("central") ?
            [{holdId:"demo",subject:"Revisão do pedido",maybeSent:true,failed:false}] : [], waiting:[],
        };
        const o = args.origin as import("./communication/records").Origin;
        active = s.id;
        if (o.kind === "whatsapp") emit("papeo://wa-reveal", {id:s.id,chat:o.chat,message:o.message,owner:args.scope});
        if (o.kind === "talk") emit("papeo://talk-reveal", {id:s.id,token:o.room,message:o.message,owner:args.scope});
        return snap();
      }
      case "central_wa_search": {
        const s = services.find((x) => x.id === (args.scope as AccountScope).id);
        if (locked || !s?.whatsappReader || !inMode(s,currentMode()) || fingerprint(s) !== JSON.stringify(args.scope)) throw "Conta inválida.";
        return waMock(cmd,{...args, id:s.id});
      }
      case "local_assist": {
        const request=args.request as import("./communication/assist").Ask;
        if(request.kind==="cancel")return {kind:"cancelled"};
        const s=services.find(x=>x.id===(args.scope as AccountScope).id);
        if(!request.consent||locked||!s||!inMode(s,currentMode())||fingerprint(s)!==JSON.stringify(args.scope))throw "Conta inválida.";
        if(params.has("assistOff"))throw "O Ollama local não respondeu.";
        if(request.kind==="list")return {kind:"models",models:params.has("semModelo")?[]:[{name:"modelo-simulado:1b",digest:"a".repeat(64)}]};
        if(!request.text.trim()||request.text.length>6000)throw "Trecho inválido.";
        return new Promise(resolve=>setTimeout(()=>resolve({kind:"result",limited:false,text:{
          summary:"O grupo combinou revisar o relatório antes da reunião.",
          reply:"Obrigado! Vou conferir o relatório e retorno com os pontos para revisão.",
          tasks:"- Conferir o relatório\n- Marcar a reunião",
          translate:request.language==="en"?"Let us review the report.":"Vamos revisar o relatório.",
        }[request.operation]}),params.has("assistLongo")?2500:120));
      }
      case "central_deadlines":
      case "central_list":
      case "central_change": {
        const s = services.find((x) => x.id === (args.scope as AccountScope).id);
        if (locked || !s || !inMode(s, currentMode()) || fingerprint(s) !== JSON.stringify(args.scope)) throw "Conta inválida.";
        const rows = boards.get(fingerprint(s)) ?? [];
        if(cmd==="central_deadlines")return rows.flatMap(r=>r.data.kind==="follow"&&r.data.state!=="done"&&r.data.due!=null?[r.data.due]:[]);
        if (cmd === "central_change") {
          const item: Item = JSON.parse(JSON.stringify(args.item));
          const pos = rows.findIndex((i) => i.key === item.key);
          if ((pos < 0 && (args.remove || item.revision !== 0)) ||
              (pos >= 0 && rows[pos].revision !== item.revision)) throw "Este item mudou. Reabra a central antes de continuar.";
          if (!args.remove && item.data.kind === "workspace") {
            const panes = item.data.panes;
            if (panes.length < 2 || panes.length > 3 || panes[0].id !== s.id || new Set(panes.map(p=>p.id)).size !== panes.length ||
              panes.some(p => !services.some(v => !v.detached && inMode(v,currentMode()) && fingerprint(v) === JSON.stringify(p)))) throw "Conta inválida.";
          }
          if (item.data.kind === "bookmark" && (s.kind !== "discord" || !isChannel(item.data.url))) throw "URL inválida.";
          item.revision = ++boardRevision;
          if (args.remove) rows.splice(pos, 1);
          else if (pos >= 0) rows[pos] = item;
          else rows.push(item);
          boards.set(fingerprint(s), rows);
          emit("papeo://central-changed", s.id);
        }
        const visible = structuredClone(rows);
        for (const r of visible) {
          if (r.data.kind === "workspace" && r.data.panes.some(p =>
            !services.some(v => !v.detached && inMode(v,currentMode()) && fingerprint(v) === JSON.stringify(p)))) r.data.panes = [];
        }
        return visible;
      }
      case "social_open": {
        const s = find();
        if (locked || !inMode(s,currentMode()) || active !== s.id || s.session !== args.session || !destination(s) ||
          (args.channel && (s.kind !== "discord" || !isChannel(String(args.channel))))) throw "URL inválida.";
        return;
      }
      case "open_chat": {
        const s = find();
        active = s.id;
        s.loaded = true;
        s.status = "ok";
        return snap();
      }
      case "reload_service": {
        const s = find();
        s.status = "ok";
        return null;
      }
      case "send_reply":
        return new Promise((resolve, reject) =>
          setTimeout(() => {
            try {
              sendReply(String(args.id), String(args.chat), String(args.text), (args.open as string | null) ?? undefined);
              resolve(snap());
            } catch (e) {
              reject(e);
            }
          }, 900),
        );
      case "show_app":
        if (args.id) active = String(args.id);
        return snap();
      case "hide_popover":
        return null;
      case "plugin:opener|open_url":
        window.open(String(args.url), "_blank", "noopener");
        return null;
      case "split_open":
      case "split_place": {
        const id = String(args.id);
        const side: SplitSide = args.side ? (args.side as SplitSide) : args.left === true ? "left" : "right";
        const ratios = args.ratios ? (args.ratios as number[]) : args.ratio !== undefined ? [Number(args.ratio)] : [];
        const pane = typeof args.pane === "number" ? args.pane : null;
        const front = side === "left" || side === "top";
        if (services.find((s) => s.id === id)?.detached) throw "Volte a conta para a janela principal antes de dividir a tela.";
        if (!split) {
          if (!active || active === id) throw "Abra outra conta antes de dividir a tela.";
          split = { dir: sideDir(side), panes: front ? [id, active] : [active, id], ratios: fitRatios(ratios, 2) };
        } else {
          const n = split.panes.length;
          const from = split.panes.indexOf(id);
          if (pane !== null && pane < n) {
            if (from >= 0) [split.panes[from], split.panes[pane]] = [split.panes[pane], split.panes[from]];
            else split.panes[pane] = id;
          } else if (from >= 0) {
            split.panes.splice(from, 1);
            if (front) split.panes.unshift(id);
            else split.panes.push(id);
            if (n === 2 && split.dir !== sideDir(side)) {
              split.dir = sideDir(side);
              split.ratios = fitRatios(ratios.length ? ratios : split.ratios, 2);
            }
          } else {
            if (n >= SPLIT_MAX_PANES) throw "A tela já está dividida em três.";
            if (front) split.panes.unshift(id);
            else split.panes.push(id);
            split.ratios = fitRatios(ratios, n + 1);
          }
        }
        active = id;
        return snap();
      }
      case "detach_service":
      case "attach_service":
        find().detached = cmd === "detach_service";
        return snap();
      case "split_close":
        split = null;
        return snap();
      case "split_dir":
        if (split) {
          split.dir = args.dir === "rows" ? "rows" : "columns";
          split.ratios = fitRatios(args.ratios ?? split.ratios, split.panes.length);
        }
        return snap();
      case "split_ratio":
        if (split) split.ratios = fitRatios([Number(args.ratio), ...split.ratios.slice(1)], split.panes.length);
        return null;
      case "split_ratios":
        if (split && Array.isArray(args.ratios) && args.ratios.length + 1 === split.panes.length) {
          split.ratios = fitRatios(args.ratios, split.panes.length);
        }
        return null;
      case "set_content_area": {
        const a = args.area as { width: number; height: number } | undefined;
        if (a) area = { width: a.width, height: a.height };
        return null;
      }
      case "activate_service":
        if (split && args.id && !split.panes.includes(String(args.id))) {
          split.panes[Math.max(0, split.panes.indexOf(active ?? ""))] = String(args.id);
        } else if (!args.id) split = null;
        active = (args.id as string | null) ?? null;
        if (active) {
          const s = find();
          s.loaded = true;
          // `?alertas`: mantém o aviso visível na barra de cima ao abrir a conta.
          if (!params.has("alertas")) s.status = "ok";
          s.idleMinutes = 0;
        }
        return snap();
      case "add_service": {
        const kind = args.kind as ServiceView["kind"];
        if ((kind === "custom" || kind === "email") && !args.url) throw "Informe a URL do serviço.";
        const id = `svc-${Math.random().toString(16).slice(2, 8)}`;
        const base = (args.name as string) || DEFAULT_NAME[kind] || networks.find((n) => n.url === args.url)?.name || String(args.url);
        let name = base;
        for (let n = 2; !args.name && services.some((s) => s.name === name); n++) name = `${base} ${n}`;
        services.push(mk(id, kind, name, (args.url as string) || DEFAULT_URL[kind] || "", true, 0));
        if (args.reader && (kind === "gmail" || kind === "email" || kind === "outlook")) mailSetup.add(id);
        if (args.reader && kind === "whatsapp")
          Object.assign(services.at(-1)!, { whatsappReader: true, loaded: false, mailStatus: { state: "noPassword" } });
        active = id;
        return snap();
      }
      case "remove_service":
        services.splice(services.indexOf(find()), 1);
        leaveSplit(String(args.id));
        if (active === args.id) active = null;
        return snap();
      case "customize_service": {
        const s = find();
        s.name = String(args.name);
        s.color = (args.color as string | null) || undefined;
        s.emoji = (args.emoji as string | null) || undefined;
        s.context = (args.context as ServiceView["context"] | null) ?? undefined;
        return snap();
      }
      case "move_service": {
        const s = find();
        services.splice(services.indexOf(s), 1);
        services.splice(Math.min(Number(args.to), services.length), 0, s);
        return snap();
      }
      case "set_notifications":
        find().notifications = Boolean(args.enabled);
        if (args.enabled) find().mutedUntil = undefined;
        return snap();
      case "mute_service":
        find().mutedUntil = Number(args.minutes) > 0 ? now() + Number(args.minutes) * 60 : undefined;
        return snap();
      case "set_media_policy":
        find().media = args.policy as ServiceView["media"];
        return snap();
      case "set_zoom": {
        const s = find();
        const target = (args.zoom as number | null) ?? s.zoom + Number(args.delta ?? 0);
        s.zoom = Math.round(Math.min(2, Math.max(0.5, target)) * 10) / 10;
        return snap();
      }
      case "set_hibernation": {
        const s = find();
        s.hibernateAfterMinutes = Number(args.minutes);
        if (args.policy) s.memoryPolicy = args.policy as ServiceView["memoryPolicy"];
        if (args.policy === "always" && !s.loaded && !usesReader(s)) {
          s.loaded = true;
          s.status = "ok";
          s.idleMinutes = 0;
        }
        return snap();
      }
      case "mail_folders":
        needNet();
        return mailbox.folders;
      case "mail_folder_counts":
        needNet();
        return mailbox.counts();
      case "mail_list": {
        needNet();
        const all = mailbox.search(String(args.folder), args);
        const skip = Number(args.skip ?? 0);
        if (skip > 0) checkGen(args);
        return { messages: all.slice(skip, skip + 50), total: all.length, validity: gen(args.folder) };
      }
      case "mail_search_folder":
        // `?buscafalha`: uma das pastas não responde (spec 66, R4).
        if (params.has("buscafalha") && args.folder === "Projetos") throw "O servidor não respondeu.";
        return new Promise((r) => setTimeout(() => r(mailbox.search(String(args.folder), args).length), 250));
      case "mail_sender_check":
        return mailbox.suspicion((args.from as MailAddr).email);
      case "mail_sender_known":
        mailbox.trust((args.from as MailAddr).email);
        return undefined;
      case "mail_invitation_reply": {
        needNet();
        checkGen(args);
        if (params.has("convitefalha")) throw "Não foi possível responder ao convite: o servidor recusou.";
        mailbox.invite(String(args.answer).toUpperCase());
        return new Promise((r) => setTimeout(() => r(params.has("convitetalvez")
          ? "A resposta do convite pode ter sido enviada: o servidor não respondeu." : null), 400));
      }
      case "mail_invitation_calendar":
        needNet();
        checkGen(args);
        return !params.has("semagenda");
      // Pastas (spec 73). `?pastafalha`: o servidor recusa.
      case "mail_folder_create":
      case "mail_folder_rename":
      case "mail_folder_delete":
      case "mail_folder_empty": {
        needNet();
        if (params.has("pastafalha")) throw "O servidor recusou.";
        const s = find();
        const path = String(args.folder ?? "");
        const rules = s.mail?.rules ?? [];
        if (cmd === "mail_folder_delete" && rules.some((r) => r.folder === path))
          throw "Uma regra leva e-mails para esta pasta. Mude ou exclua a regra antes.";
        const out = cmd === "mail_folder_create" ? mailbox.create(args.parent as string | null, String(args.name))
          : cmd === "mail_folder_rename" ? { path: mailbox.rename(path, String(args.name)), notice: null }
          : cmd === "mail_folder_delete" ? mailbox.removeFolder(path)
          : mailbox.empty(path, args.seen as import("./api").MailEmptying | null);
        return new Promise((r) => setTimeout(() => r(out), 300));
      }
      case "auto_backup_state":
        return { ...autoBackup };
      case "auto_backup_set":
      case "auto_backup_now": {
        if (cmd === "auto_backup_set") Object.assign(autoBackup, { dir: args.dir, last: 0, error: null });
        if (autoBackup.dir) Object.assign(autoBackup, params.has("backupfalha")
          ? { error: "A pasta do backup não foi encontrada." }
          : { last: Math.floor(Date.now() / 1000), error: null });
        return new Promise((r) => setTimeout(() => r({ ...autoBackup }), 300));
      }
      case "set_mail_rules": {
        const s = find();
        if (!s.mail) throw "Esta conta não tem o e-mail por IMAP configurado.";
        const rules = args.rules as import("./api").MailRule[];
        if (rules.some((r) => !r.from.trim() && !r.to.trim() && !r.subject.trim())) throw "Informe de quem, para quem ou o assunto da regra.";
        if (rules.some((r) => !r.folder && !r.seen && !r.flagged)) throw "Escolha o que a regra faz.";
        s.mail = { ...s.mail, rules: rules.length ? structuredClone(rules) : undefined };
        const out = snap();
        void emit("papeo://state", out);
        return out;
      }
      case "mail_apply_rules": {
        needNet();
        const rules = (find().mail?.rules ?? []).filter((r) => r.enabled);
        return new Promise((r) => setTimeout(() => r({ ...mailbox.apply(rules), validity: gen("INBOX") }), 400));
      }
      case "mail_cached":
        // Lista guardada (spec 27): as 50 mais novas da Caixa de Entrada.
        return {
          folders: mailbox.folders,
          lists: [{ path: "INBOX", total: mailbox.messages("INBOX").length, messages: mailbox.messages("INBOX").slice(0, 50), validity: gen("INBOX") }],
        };
      case "mail_search_session": {
        if (args.end == null) {
          if (locked) throw "Desbloqueie o Papeo primeiro.";
          return ++searchSession;
        }
        if (args.end === searchSession) searchSession++;
        return 0;
      }
      case "mail_search_global": {
        // Busca global (spec 47): demora um pouco, como o servidor; `?alertas`
        // simula a conta de e-mail sem conexão.
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        const s = services.find(x => fingerprint(x) === JSON.stringify(args.scope));
        if (!s?.mail || !usesReader(s) || !inMode(s,currentMode())) return { state: "noReader", hits: [] };
        if (args.ticket !== searchSession) return { state: "off", hits: [] };
        if (!settings.mailGlobalSearch) return { state: "off", hits: [] };
        if (params.has("alertas") && s.kind === "email") return { state: "offline", hits: [] };
        const q = String(args.query ?? "").toLowerCase();
        const hits = mailbox
          .messages("INBOX")
          .filter((m) => `${m.subject} ${m.from.name} ${m.preview}`.toLowerCase().includes(q))
          .slice(0, 5)
          .map((message) => ({ folder: "INBOX", role: "inbox", validity: gen("INBOX"), message }));
        return new Promise((r) => setTimeout(() => r(args.ticket !== searchSession || locked || !inMode(s,currentMode())
          ? { state: "off", hits: [] } : { state: "ok", hits }), 600));
      }
      case "mail_reveal": {
        const s = find();
        if (locked || (args.scope && (!inMode(s,currentMode()) || fingerprint(s)!==JSON.stringify(args.scope)))) throw "Conta inválida.";
        active = s.id;
        void emit("papeo://mail-reveal", { id: s.id, query: args.subject, uid: args.uid, validity: args.validity, folder: args.folder, owner: args.scope });
        return snap();
      }
      case "mail_open": {
        if (mockOffline) {
          const k = kept.get(keptKey(args.folder, args.uid));
          if (!k || k.validity !== args.validity) throw OFFLINE;
          // A cópia guardada não leva o pedido de confirmação (spec 56, R4).
          return { ...marked(args.folder, k.view), receiptTo: null, offline: true, savedAt: k.savedAt };
        }
        checkGen(args);
        const view = mailbox.open(String(args.folder), Number(args.uid));
        if (!args.peek) keep(String(args.folder), view, 10 * 1024 * 1024);
        return marked(args.folder, view);
      }
      case "mail_offline_index": {
        const by = new Map<string, { folder: string; validity: number; uids: number[] }>();
        for (const k of kept.values()) {
          const g = by.get(`${k.folder}\u0000${k.validity}`) ?? { folder: k.folder, validity: k.validity, uids: [] };
          g.uids.push(k.view.uid);
          by.set(`${k.folder}\u0000${k.validity}`, g);
        }
        return settings.mailOffline ? [...by.values()] : [];
      }
      case "mail_offline_usage":
        return {
          accounts: kept.size
            ? [{ id: "svc-d", messages: kept.size, bytes: kept.size * 38_000 + [...kept.values()].reduce((n, k) => n + k.atts.length * 182_000, 0), full: false }]
            : [],
          diskFree: 1.5 * 1024 ** 3,
        };
      case "mail_offline_trim_preview": {
        // Demonstração: 100 MB tiraria metade do guardado.
        const q = args.quota as Settings["mailOfflineQuota"];
        const limit = q.mode === "total" ? q.totalMb : (q.accounts["svc-d"] ?? 200);
        if (limit > 100 || !kept.size) return [];
        const n = Math.ceil(kept.size / 2);
        return [{ id: "svc-d", messages: n, bytes: n * 38_000 }];
      }
      case "mail_offline_clear":
        kept.clear();
        return undefined;
      case "mail_prefetch": {
        if (!settings.mailOffline || mockOffline) return { saved: 0, next: null };
        const skip = Number(args.skip ?? 0);
        const all = mailbox.messages("INBOX");
        const page = all.slice(skip, skip + 50);
        let n = 0;
        for (const m of page) {
          if (kept.has(keptKey("INBOX", m.uid))) continue;
          const seen = m.seen;
          const view = mailbox.open("INBOX", m.uid);
          m.seen = seen;
          keep("INBOX", { ...view, seen }, 2 * 1024 * 1024);
          n++;
        }
        return { saved: n, next: page.length && skip + page.length < all.length ? skip + page.length : null };
      }
      case "mail_set_flag":
        needNet();
        checkGen(args);
        mailbox.flag(String(args.folder), args.uids as number[], String(args.flag), Boolean(args.on));
        return undefined;
      case "mail_receipt":
        needNet();
        checkGen(args);
        // `?recibofalha`: o servidor de envio recusa a confirmação.
        if (args.send && new URLSearchParams(location.search).has("recibofalha")) {
          throw "Não foi possível enviar a confirmação de leitura: o servidor recusou.";
        }
        // `?recibotalvez`: o servidor não responde; pode ter saído.
        if (args.send && new URLSearchParams(location.search).has("recibotalvez")) {
          mailbox.receipt(String(args.folder), Number(args.uid));
          return "A confirmação de leitura pode ter sido enviada: o servidor não respondeu.";
        }
        return mailbox.receipt(String(args.folder), Number(args.uid));
      case "mail_move":
      case "mail_delete":
        needNet();
        checkGen(args);
        mailbox.remove(String(args.folder), args.uids as number[]);
        return { uids: [], validity: null };
      case "mail_mark_all_read":
        needNet();
        return undefined;
      // Leitor do Talk (spec 29): conversas de exemplo, sem servidor.
      case "talk_login":
      case "talk_login_cancel":
      case "talk_read":
      case "talk_react":
      case "talk_upload":
      case "talk_upload_bytes":
        return undefined;
      case "talk_logout":
        return snap();
      case "talk_change": {
        const {id,room,action}=args.change as {id:number;room:string;action:{kind:string;text:string}};
        if (action.kind !== "inspect") {
          talkChanges.set([(args.scope as {id:string}).id,room,id].join("/"),action.kind === "delete" ? null : action.text);
        }
        const allowed = !new URLSearchParams(location.search).has("talkLegado");
        return {edit:allowed,delete:allowed};
      }
      case "talk_rooms":
        return [
          { token: "equipe01", name: "Equipe", kind: 2, unread: 2, mention: true, favorite: true, activity: Date.now() / 1000, last: { author: "Bia", text: "Subi o relatório", own: false }, lastId: 3, readOnly: false, hasCall: false, avatarVersion: "" },
          { token: "carlos01", name: "Carlos Lima", kind: 1, unread: 0, mention: false, favorite: false, activity: Date.now() / 1000 - 3600, last: { author: "Você", text: "Combinado", own: true }, lastId: 9, readOnly: false, hasCall: false, avatarVersion: "" },
        ];
      case "talk_messages": {
        // Dois blocos: a última mensagem cita a "Bom dia, @Bia" do bloco
        // anterior, para exercitar o clique na citação (spec 29 R17).
        const now = Date.now() / 1000;
        const filler = (from: number, to: number) =>
          Array.from({ length: to - from + 1 }, (_, k) => ({
            id: from + k, author: k % 2 ? "Você" : "Bia", authorId: k % 2 ? "eu" : "bia", own: k % 2 === 1,
            time: now - 900 + (from + k) * 4, text: `Mensagem ${from + k}`, system: false, files: [], parent: null, reactions: [], replyable: true,
          }));
        if (args.before)
          return {
            messages: [
              { id: 1, author: "Bia", authorId: "bia", own: false, time: now - 900, text: "Bom dia!", system: false, files: [], parent: null, reactions: [{ emoji: "👍", count: 1, mine: true }], replyable: true },
              { id: 2, author: "Você", authorId: "eu", own: true, time: now - 896, text: "Bom dia, @Bia", system: false, files: [], parent: null, reactions: [], replyable: true },
              ...filler(3, 49),
            ],
            last: 49,
            first: 1,
            more: false,
          };
        return {
          messages: [
            ...filler(50, 98).flatMap(m=>{
              const text=talkChanges.get([args.id,args.token,m.id].join("/"));
              return text===null?[]:[{...m,text:text??m.text}];
            }),
            { id: 99, author: "Bia", authorId: "bia", own: false, time: now - 60, text: "Subi o relatório", system: false, files: [{ id: "77", name: "relatorio.pdf", path: "Talk/relatorio.pdf", mime: "application/pdf", size: 120000, preview: false }, { id: "78", name: "Talk recording from 2026-12-10 09-12-33 (Bia).mp3", path: "Talk/gravacao.mp3", mime: "audio/mpeg", size: 96000, preview: false }], parent: { id: 2, author: "Você", text: "Bom dia, @Bia" }, reactions: [], replyable: true },
          ],
          last: 99,
          first: 50,
          more: true,
        };
      }
      // Etiquetas do Talk (spec 60): na memória, com os limites do backend.
      case "talk_labels":
        return talkLabelList();
      case "talk_label_set": {
        const room = String(args.room);
        const kept = args.msg as TalkKept;
        const name = String(args.name).replace(/\s+/g, " ").trim().slice(0, 40);
        if (!name) throw "Dê um nome à etiqueta.";
        const had = talkLabels.find((l) => l.room === room && l.msg.id === kept.id);
        if (had) {
          had.name = name;
          had.note = String(args.note).trim().slice(0, 500);
        } else {
          if (talkLabels.length >= 500) throw "Limite de 500 etiquetas nesta conta. Tire alguma para pôr outra.";
          talkLabels.push({
            room,
            roomName: String(args.roomName),
            name,
            note: String(args.note).trim().slice(0, 500),
            at: Math.floor(Date.now() / 1000),
            msg: { ...kept, text: kept.text.slice(0, 4000), files: kept.files.slice(0, 10), deleted: false },
          });
        }
        return talkLabelList();
      }
      case "talk_label_remove":
        talkLabels = talkLabels.filter((l) => !(l.room === String(args.room) && l.msg.id === Number(args.msg)));
        return talkLabelList();
      case "talk_wait":
        return new Promise((r) =>
          setTimeout(() => r({ messages: [], last: Number(args.after), first: Number(args.after), more: false }), 30000),
        );
      case "talk_send":
        return { id: Date.now(), author: "Você", authorId: "eu", own: true, time: Date.now() / 1000, text: String(args.text), system: false, files: [], parent: null, reactions: [], replyable: true };
      case "talk_mentions":
        return [{ insert: "bia", label: "Bia" }];
      case "talk_avatar":
      case "talk_preview":
        return null;
      case "talk_file":
        return "/Users/voce/Downloads/arquivo";
      // Transcrição de arquivo de áudio (spec 59): a vez de transcrever e
      // os modelos vivem no mock do WhatsApp.
      case "talk_transcribe":
      case "transcribe_cancel":
        return waMock(cmd, args);
      case "mail_transcribe":
        attachmentNet(args, [Number(args.index)]);
        if (!mockOffline) checkGen(args);
        return waMock(cmd, args);
      case "mail_save_attachment":
        attachmentNet(args, [Number(args.index)]);
        if (!mockOffline) checkGen(args);
        return "/Users/voce/Downloads/anexo.pdf";
      case "mail_contacts": {
        const q = String(args.query).trim().toLowerCase();
        const known = [
          { name: "Ana Souza", email: "ana.souza@exemplo.com" },
          { name: "Carlos Lima", email: "carlos@empresa.com.br" },
          { name: "Dani Rocha", email: "dani.rocha@exemplo.com" },
          { name: "", email: "financeiro@empresa.com.br" },
        ];
        return q ? known.filter((a) => a.name.toLowerCase().includes(q) || a.email.includes(q)) : [];
      }
      case "mail_save_attachments":
        attachmentNet(args, args.indices as number[]);
        if (!mockOffline) checkGen(args);
        return `/Users/voce/Downloads/${String(args.subject || "Anexos")}`;
      case "mail_forward_attachments": {
        // Encaminhar com os anexos (spec 42, R27–R29): guardado vai sem
        // rede; o resto, só com ela. O conteúdo é de mentira, do tamanho
        // listado (até 25 MB somados).
        const k = kept.get(keptKey(args.folder, args.uid));
        if (!mockOffline) checkGen(args);
        const view = mockOffline ? k?.view : mailbox.open(String(args.folder), Number(args.uid));
        let total = 0;
        return (args.indices as number[]).map((index) => {
          const a = view?.attachments.find((x) => x.index === index);
          if (!a) return { index, missing: "Anexo não encontrado." };
          if (mockOffline && !k?.atts.includes(index)) return { index, missing: "Não foi guardado para usar sem rede." };
          if (total + a.size > 25 * 1024 * 1024) return { index, missing: "Os anexos passam de 25 MB." };
          total += a.size;
          return { index, name: a.name, data: "A".repeat(Math.ceil(a.size / 3) * 4) };
        });
      }
      case "mail_preview_attachment":
        attachmentNet(args, [Number(args.index)]);
        if (!mockOffline) checkGen(args);
        // Sem a janela nativa no navegador: finge que abriu.
        return true;
      case "mail_reveal_file":
        return undefined;
      case "mail_send": {
        const draft = args.draft as import("./api").MailDraft;
        if (!draft.to.length && !draft.cc.length && !draft.bcc.length) throw "Informe para quem enviar.";
        (window as unknown as { papeoMockLastSend?: unknown }).papeoMockLastSend = draft;
        return undefined;
      }
      case "mail_save_draft": {
        // `?semrascunhos`: conta sem a pasta Rascunhos.
        if (new URLSearchParams(location.search).has("semrascunhos")) throw "Esta conta não tem pasta Rascunhos no servidor.";
        const draft = args.draft as import("./api").MailDraft;
        // O rascunho guarda o pedido de confirmação de entrega (spec 61).
        draftDelivery = draft.delivery ?? false;
        draftRemind = draft.remindDays ?? null;
        (window as unknown as { papeoMockLastDraft?: unknown }).papeoMockLastDraft = draft;
        return draft.draftToken ?? Math.random().toString(16).slice(2).padEnd(24, "0").slice(0, 24);
      }
      case "mail_compose_window":
        // No navegador, a janela do editor é `#compose` numa aba nova (com a
        // mesma busca, `?demo`, para a conta existir lá).
        localStorage.setItem("papeo.compose", JSON.stringify({ id: args.id, start: args.start }));
        window.open(`${location.pathname}${location.search}#compose`, "_blank");
        return undefined;
      case "mail_compose_start": {
        const saved = localStorage.getItem("papeo.compose");
        if (!saved) throw "Não deu para abrir o editor.";
        return JSON.parse(saved);
      }
      case "mail_compose_dirty":
        return undefined;
      case "mail_view_window":
        // No navegador, a janela da mensagem é `#mailview` numa aba nova.
        if (locked) throw "O Papeo está bloqueado.";
        localStorage.setItem("papeo.mailview", JSON.stringify({ ...(args.opening as object), id: args.id, owner: args.scope }));
        window.open(`${location.pathname}${location.search}#mailview`, "_blank");
        return undefined;
      case "mail_view_start": {
        const saved = localStorage.getItem("papeo.mailview");
        if (!saved) throw "Não deu para abrir a mensagem.";
        const opening = JSON.parse(saved) as import("./api").MailViewOpening;
        const account = services.find((s) => s.id === opening.id);
        if (!account?.mail || fingerprint(account) !== JSON.stringify(opening.owner)) throw "Conta inválida.";
        if (locked || !usesReader(account) || !inMode(account, currentMode())) {
          return { waitingFor: opening.id };
        }
        localStorage.removeItem("papeo.mailview");
        mailView = { owner: opening.owner, automatic: true, seq: 0, printing: false };
        return opening;
      }
      case "mail_view_print": {
        refreshMailView();
        const view = mailView;
        const account = services.find((s) => s.id === view?.owner.id);
        if (!view || locked || !account || !usesReader(account) || !inMode(account, currentMode())) return false;
        const seq = Number(args.seq);
        if (args.step === "finish") {
          if (!view.printing || view.seq !== seq) return false;
          view.printing = false;
          if (navigator.userAgent.includes("Mac")) window.print();
          return true;
        }
        if (seq <= view.seq || (args.step === "automatic" && !view.automatic)) return false;
        view.seq = seq;
        view.printing = true;
        return true;
      }
      case "mail_compose_close":
        window.close();
        return undefined;
      case "mail_discard_draft":
        return undefined;
      case "mail_open_draft":
        checkGen(args);
        return {
          to: ["ana@exemplo.com"],
          cc: [],
          bcc: ["chefe@exemplo.com"],
          subject: "Proposta (rascunho)",
          body: "Oi, Ana!\n\nSegue a proposta",
          inReplyTo: null,
          references: [],
          attachments: [],
          draftToken: null,
          replaces: { folder: String(args.folder), uid: Number(args.uid) },
          receipt: false,
          delivery: draftDelivery,
          remindDays: draftRemind,
        };
      case "mail_send_later": {
        const draft = args.draft as import("./api").MailDraft;
        if (!draft.to.length && !draft.cc.length && !draft.bcc.length) throw "Informe para quem enviar.";
        (window as unknown as { papeoMockLastSend?: unknown }).papeoMockLastSend = draft;
        return startHold(String(args.id), draft);
      }
      case "mail_send_cancel": {
        const holdId = String(args.holdId);
        const timer = held.get(holdId);
        if (timer === undefined) return null;
        clearTimeout(timer);
        held.delete(holdId);
        return drafts.get(holdId) ?? null;
      }
      case "mail_send_waiting":
        // A lista desta janela já vem de `queueSend`; o mock não tem outras.
        return [];
      // Envio agendado (spec 41): fila só na memória. `?demo` traz dois
      // exemplos no Gmail (um atrasado).
      case "mail_schedule": {
        const draft = args.draft as import("./api").MailDraft;
        if (!draft.to.length && !draft.cc.length && !draft.bcc.length) throw "Informe para quem enviar.";
        const at = Number(args.at);
        if (at < now() + 60) throw "Escolha uma hora pelo menos 1 minuto à frente.";
        const id = String(args.id);
        if (scheduled.filter((x) => x.id === id).length >= 20) throw "Esta conta já tem 20 e-mails agendados. Envie ou cancele um antes de agendar outro.";
        const item = { id, draft, view: { schedId: Math.random().toString(16).slice(2).padEnd(24, "0").slice(0, 24), subject: draft.subject, to: [...draft.to, ...draft.cc, ...draft.bcc], at, state: "waiting" as const, error: null } };
        scheduled.push(item);
        void emit("papeo://mail-scheduled", { id });
        return item.view;
      }
      case "mail_scheduled":
        return scheduled.filter((x) => x.id === args.id &&
          (!x.draft.owner || JSON.stringify(x.draft.owner) === JSON.stringify(args.scope)))
          .map((x) => x.view).sort((a, b) => a.at - b.at);
      case "mail_schedule_cancel":
      case "mail_schedule_edit":
      case "mail_schedule_now": {
        const i = scheduled.findIndex((x) => x.view.schedId === args.schedId);
        if (i < 0) throw "Este e-mail agendado não existe mais.";
        if (scheduled[i].id !== args.id || (scheduled[i].draft.owner &&
            JSON.stringify(scheduled[i].draft.owner) !== JSON.stringify(args.scope))) throw "Conta inválida.";
        const [item] = scheduled.splice(i, 1);
        item.draft.owner = args.scope as AccountScope;
        void emit("papeo://mail-scheduled", { id: item.id });
        if (cmd === "mail_schedule_edit") return item.draft;
        if (cmd === "mail_schedule_now") return startHold(item.id, item.draft);
        return undefined;
      }
      case "mail_unsent":
        // `?naoenviado`: um e-mail que sobrou da sessão anterior.
        if (new URLSearchParams(location.search).has("naoenviado") && !unsentTaken) {
          unsentTaken = true;
          return [
            {
              holdId: "0".repeat(24),
              draft: { to: ["ana@exemplo.com"], cc: [], bcc: [], subject: "Proposta", body: "Segue a proposta.", attachments: [] },
              maybeSent: false,
              error: null,
            },
          ];
        }
        return [];
      case "dismiss_silence_summary":
        silence = null;
        return snap();
      case "mail_unsent_taken":
        return undefined;
      case "set_mail_signature": {
        const s = find();
        if (!s.mail) throw "Esta conta não tem o e-mail por IMAP configurado.";
        const text = String(args.signature).trim().slice(0, 2000);
        s.mail = { ...s.mail, signature: text || undefined };
        const html = text && typeof args.html === "string" ? args.html : "";
        if (html) signatureHtml.set(s.id, html);
        else signatureHtml.delete(s.id);
        s.signatureRich = Boolean(html);
        return snap();
      }
      case "set_mail_aliases": {
        const s = find();
        if (!s.mail) throw "Esta conta não tem o e-mail por IMAP configurado.";
        const me = s.mail.user.toLowerCase();
        const list = [...new Set((args.aliases as string[]).map((a) => a.trim().toLowerCase()))]
          .filter((a) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(a) && a !== me)
          .slice(0, 20);
        s.mail = { ...s.mail, aliases: list.length ? list : undefined };
        // Como o `publish` do backend: quem pediu não aplica a resposta.
        const out = snap();
        void emit("papeo://state", out);
        return out;
      }
      case "mail_signature": {
        const s = find();
        if (!s.mail) throw "Esta conta não tem o e-mail por IMAP configurado.";
        return { text: s.mail.signature ?? "", html: signatureHtml.get(s.id) ?? "" };
      }
      case "wa_use_site": {
        const s = find();
        s.whatsappReader = false;
        s.mailStatus = undefined;
        siteView.delete(s.id);
        active = s.id;
        s.loaded = true;
        // Como o `publish` do backend: o leitor que pediu não aplica a resposta.
        const out = snap();
        void emit("papeo://state", out);
        return out;
      }
      case "mail_show_site": {
        const s = find();
        if (args.site) siteView.add(s.id);
        else siteView.delete(s.id);
        // WhatsApp pelo site passando ao leitor (spec 52, R7).
        if (!args.site && s.kind === "whatsapp" && !s.whatsappReader)
          Object.assign(s, { whatsappReader: true, mailStatus: { state: "noPassword" } });
        active = s.id;
        s.loaded = Boolean(args.site);
        return snap();
      }
      case "mail_microsoft_cancel":
        return undefined;
      case "mail_microsoft_login": {
        // Simula o navegador: entra como a conta de exemplo.
        const s = find();
        s.mail = {
          host: "outlook.office365.com",
          port: 993,
          user: "voce@outlook.com",
          sleepSite: Boolean(args.sleepSite),
          auth: "microsoft",
        };
        s.mailStatus = { state: "ok" };
        return snap();
      }
      case "set_mail_account": {
        // Simula: senha "errada" é recusada; o resto conecta na hora.
        const s = find();
        const input = args.account as import("./api").MailInput | null;
        if (!input) {
          delete s.mail;
          delete s.mailStatus;
          return snap();
        }
        if (s.mail?.auth === "microsoft") {
          s.mail = { ...s.mail, sleepSite: input.sleepSite };
          return snap();
        }
        if (!input.password && !s.mail) throw "Digite a senha: ela vale só para o servidor e o usuário em que foi informada.";
        s.mail = {
          host: input.host,
          port: input.port || (input.starttls ? 143 : 993),
          user: input.user,
          sleepSite: input.sleepSite,
          starttls: input.starttls || undefined,
          wholeInbox: (s.kind === "gmail" && input.wholeInbox) || undefined,
        };
        s.mailStatus = input.password === "errada" ? { state: "auth" } : { state: "ok" };
        return snap();
      }
      case "hibernate_service": {
        const s = find();
        s.loaded = false;
        s.status = "sleeping";
        const wasSplit = !!split?.panes.includes(String(args.id));
        leaveSplit(String(args.id));
        if (active === args.id && !wasSplit) active = null;
        return snap();
      }
      case "set_dnd": {
        const m = args.minutes as number | null;
        settings.dndUntil = m === null ? null : m === 0 ? Number.MAX_SAFE_INTEGER : now() + m * 60;
        return snap();
      }
      case "set_mode": {
        const mode = args.mode as Mode;
        if (settings.mode === "auto") {
          const scheduled = scheduledMode();
          manual = mode === scheduled ? null : { mode, scheduled };
        } else {
          settings.mode = mode;
          manual = null;
        }
        return snap();
      }
      case "set_mode_schedule":
        settings.mode = args.mode as Settings["mode"];
        settings.workHours = args.workHours as Settings["workHours"];
        manual = null;
        return snap();
      case "set_quiet_hours":
        settings.quietHours = args.quietHours as Settings["quietHours"];
        return snap();
      case "set_preferences":
        settings = { ...settings, ...(args.prefs as Partial<Settings>) };
        if (settings.mailOffline === false) kept.clear();
        return snap();
      case "set_quick_replies":
        settings = { ...settings, quickReplies: args.replies as Settings["quickReplies"] };
        return snap();
      case "set_autostart":
        autostart = Boolean(args.enabled);
        return snap();
      case "set_downloads_dir":
        settings.downloadsDir = (args.path as string | null) ?? null;
        return snap();
      case "clear_downloads":
        downloads.splice(0, downloads.length, ...downloads.filter((d) => d.state === "downloading"));
        return snap();
      case "attachment_state": {
        // `#attachment?windows`: Excel sem visualização (como no Windows);
        // `?pdf`: PDF, com "Abrir no leitor do Papeo".
        const q = new URLSearchParams(location.search);
        const pdf = q.has("pdf");
        return {
          fileName: pdf ? "Contrato assinado.pdf" : "Orçamento 2026.xlsx",
          view: q.has("windows") ? "external" : "quickLook",
          saved: false,
          editable: !pdf,
          pdf,
        };
      }
      case "attachment_save":
      case "attachment_edit":
      case "attachment_pdf":
      case "attachment_open_app":
      case "attachment_reveal":
      case "attachment_close":
        return null;
      case "preview_state":
        return { url: "https://example.com/artigo", title: "Um artigo de exemplo" };
      case "diagnostic_report": {
        // Exemplo do formato (spec 48): só códigos, números e sim/não.
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        const accounts = services.flatMap((s, i) => [
          `conta${i + 1}.tipo=${s.kind}`,
          `conta${i + 1}.carregada=${s.loaded ? "sim" : "nao"}`,
          `conta${i + 1}.estado=${s.loaded ? "ok" : "sleeping"}`,
          `conta${i + 1}.notificacoes=${s.notifications ? "sim" : "nao"}`,
        ]);
        const text = [
          "papeo-diagnostico 1",
          "",
          "[app]",
          `versao=${appVersion}`,
          "build=desenvolvimento",
          "aberto_min=12",
          "",
          "[sistema]",
          "so=windows",
          "so_versao=11 (26200)",
          "arquitetura=x86_64",
          "webview=webview2 131.0.2903.112",
          "idioma=pt",
          "aparencia=claro",
          "",
          "[config]",
          "fechar_para_bandeja=sim",
          "bloqueio=nao",
          "",
          "[contas]",
          `total=${services.length}`,
          ...accounts,
          "",
          "[atualizacoes]",
          "ultima=nunca",
          "nova_versao=nao",
          "",
          "[erros]",
          "total=1",
          "erro1=mail imap-offline ha_min:3",
          "exemplo=[removido]",
          "",
        ].join("\n");
        return { text, removed: 1 };
      }
      case "diagnostic_save":
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        return true;
      case "get_usage": {
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        const shown = (rows: UsageView["today"]) => rows.filter((r) => services.some((s) => s.id === r.id));
        return { today: shown(usage.today), week: shown(usage.week) };
      }
      case "clear_usage":
        usage = { today: [], week: [] };
        return undefined;
      case "get_memory":
        return {
          services: Object.fromEntries(
            // Leitor (IMAP, Talk) não tem site carregado: só a interface do Papeo.
            services
              .filter((s) => s.loaded && !s.mail && !s.talk)
              .map((s, i) => [s.id, (i === 0 ? 1150 : i === 1 ? 920 : 310) * MB]),
          ),
          app: 48 * MB,
        };
      case "clear_service_data": {
        const s = find();
        s.loaded = false;
        s.status = "sleeping";
        return snap();
      }
      case "get_orphan_sessions":
        return orphans;
      case "clean_orphan_sessions": {
        const n = orphans;
        orphans = 0;
        return n;
      }
      case "set_lock":
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        if (args.enabled && pin === null && !systemAuth) throw "Crie um PIN do Papeo.";
        settings.lock = { enabled: Boolean(args.enabled), afterMinutes: Number(args.afterMinutes) };
        return snap();
      case "set_appearance":
        settings.appearance = args.appearance as Settings["appearance"];
        return snap();
      case "lock_now":
        if (settings.lock.enabled) locked = true;
        return snap();
      case "unlock":
        if (pin !== null && args.pin !== pin) throw "PIN incorreto.";
        locked = false;
        return snap();
      case "set_lock_pin":
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        if (pin !== null && args.current !== pin) throw "PIN incorreto.";
        if (args.pin !== null && String(args.pin).length < 4) throw "Use pelo menos 4 caracteres.";
        if (pin === null && args.pin !== null) settings.lock.enabled = true;
        pin = (args.pin as string | null) ?? null;
        if (pin === null && !systemAuth) settings.lock.enabled = false;
        return snap();
      case "forget_lock_pin":
        pin = null;
        settings.lock.enabled = false;
        locked = false;
        return snap();
      case "open_signin_settings":
        return null;
      case "check_update":
        // Vista há dois dias: com "atualizar sozinho", já venceu a espera.
        update = { state: "available", version: nextVersion, notes: notes020, seen: Math.floor(Date.now() / 1000) - 2 * 86400 };
        return snap();
      case "install_update":
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        update = { state: "installing", percent: 40 };
        return snap();
      case "set_update_hold":
        return undefined;
      case "set_updates": {
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        const check = Boolean(args.check);
        const old = settings.updates;
        settings.updates = {
          check,
          noticeSeen: true,
          auto: check && (typeof args.auto === "boolean" ? args.auto : old.auto),
          autoAsked: old.autoAsked || typeof args.auto === "boolean",
        };
        return snap();
      }
      // Só a pasta do backup automático: os outros diálogos seguem sem resposta.
      case "plugin:dialog|open":
        return (args.options as { directory?: boolean } | undefined)?.directory ? "/Users/ana/Documentos/Backups do Papeo" : null;
      case "preview_backup":
        return { services: services.map((s) => s.name), tasks: org.tasks.filter((t) => !t.done).length, notes: 1 };
      case "sync_status":
        return syncState();
      case "sync_connect":
        return new Promise((resolve) =>
          setTimeout(() => {
            sync.signedIn = true;
            sync.needsPassphrase = new URLSearchParams(location.search).has("outro") ? "enter" : "create";
            resolve(syncState());
          }, 700),
        );
      case "sync_passphrase":
      case "sync_reset":
        if (String(args.passphrase).length < 10) throw "Use uma frase-senha com pelo menos 10 caracteres.";
        if (cmd === "sync_passphrase" && sync.needsPassphrase === "enter" && args.passphrase !== "frase de teste 123")
          throw "Frase-senha incorreta.";
        Object.assign(sync, { connected: true, needsPassphrase: null, lastSync: Math.floor(ms() / 1000), devices: 1 });
        return syncState();
      case "sync_now":
        sync.lastSync = Math.floor(ms() / 1000);
        return syncState();
      case "sync_disconnect":
        Object.assign(sync, { signedIn: false, connected: false, needsPassphrase: null, lastSync: null, devices: 0 });
        return syncState();
      case "get_organizer":
        if (locked) throw "Desbloqueie o Papeo primeiro.";
        return visible();
      case "save_task": {
        const f = args.task as {
          text: string;
          due?: string | null;
          remindAt?: number | null;
          link?: { serviceId: string; chat: string } | null;
          contactId?: string | null;
          repeat?: Task["repeat"] | null;
        };
        if (!f.text.trim()) throw "Escreva a tarefa.";
        const contact = f.link ? contactFor(f.link.serviceId, f.link.chat) : (f.contactId ?? undefined);
        const fields = {
          text: f.text.trim(),
          due: f.due ?? undefined,
          remindAt: f.remindAt ?? undefined,
          contact,
          repeat: (f.due || f.remindAt) && f.repeat ? f.repeat : undefined,
          updatedAt: ms(),
        };
        if (args.id) Object.assign(taskById(args.id), fields);
        else addTask(fields);
        emit("papeo://organizer",visible());
        return visible();
      }
      case "set_task_done": {
        const t = taskById(args.id);
        // Repete: vai para a próxima vez (aproximado no mock).
        const days = { daily: 1, weekdays: 1, weekly: 7, monthly: 30 }[t.repeat ?? "daily"];
        if (args.done && t.repeat) {
          if (t.remindAt) t.remindAt += days * 86_400;
          if (t.due) t.due = dateKey(addDays(new Date(`${t.due}T00:00`), days));
          t.doneAt = Math.floor(ms() / 1000);
          return visible();
        }
        t.done = Boolean(args.done);
        t.doneAt = t.done ? Math.floor(ms() / 1000) : undefined;
        return visible();
      }
      case "snooze_task":
        Object.assign(taskById(args.id), { remindAt: Number(args.until), done: false });
        return visible();
      case "show_task": {
        const t = taskById(args.id);
        const c = org.contacts.find((x) => x.id === t.contact);
        if (c) active = c.serviceId;
        return null;
      }
      case "reply_later": {
        const serviceId = String(args.serviceId);
        const title = String(args.chat);
        const c = recent.find((x) => x.serviceId === serviceId && x.chat === title);
        const last = c && [...c.messages].reverse().find((m) => !m.mine);
        addTask({
          text: last ? `Responder: ${last.body}` : `Responder ${title}`,
          remindAt: Number(args.at),
          contact: contactFor(serviceId, title),
        });
        return visible();
      }
      case "delete_task":
        org.tasks.splice(org.tasks.indexOf(taskById(args.id)), 1);
        return visible();
      case "save_note": {
        const link = args.link as { serviceId: string; chat: string } | null;
        const id = link ? contactFor(link.serviceId, link.chat) : String(args.contactId);
        const c = org.contacts.find((x) => x.id === id);
        if (c) c.note = String(args.note);
        return visible();
      }
      default:
        return null;
    }
  }, { shouldMockEvents: true });
}

function mk(
  id: string,
  kind: ServiceView["kind"],
  name: string,
  url: string,
  loaded: boolean,
  unread: number,
): ServiceView {
  return {
    id,
    kind,
    name,
    url,
    session: id,
    hibernateAfterMinutes: 0,
    memoryPolicy: "automatic",
    notifications: true,
    zoom: 1,
    loaded,
    unread,
    status: loaded ? "ok" : "sleeping",
    idleMinutes: null,
    inMode: true,
  };
}

/** Caixa de e-mail de exemplo para o leitor no navegador comum. */
function mockMailbox() {
  type Summary = import("./api").MailSummary;
  const folders: import("./api").MailFolder[] = [
    { path: "INBOX", name: "Caixa de Entrada", depth: 0, role: "inbox" },
    { path: "Rascunhos", name: "Rascunhos", depth: 0, role: "drafts" },
    { path: "Enviados", name: "Enviados", depth: 0, role: "sent" },
    { path: "Arquivo", name: "Arquivo", depth: 0, role: "archive" },
    { path: "Spam", name: "Spam", depth: 0, role: "junk" },
    { path: "Lixeira", name: "Lixeira", depth: 0, role: "trash" },
    { path: "Projetos", name: "Projetos", depth: 0, role: null },
  ];
  const nowSecs = Math.floor(Date.now() / 1000);
  const people = ["Ana Souza", "Banco Exemplo", "Carlos Lima", "Equipe Papeo", "Dani Rocha"];
  const subjects = [
    "Reunião de quinta",
    "Seu extrato chegou",
    "Proposta revisada",
    "Novidades da semana",
    "Fotos da viagem",
  ];
  const boxes = new Map<string, Summary[]>();
  boxes.set(
    "INBOX",
    Array.from({ length: 64 }, (_, i) => ({
      uid: 1000 - i,
      from: { name: people[i % 5], email: `contato${i % 5}@exemplo.com` },
      to: [{ name: "Você", email: "voce@exemplo.com" }],
      subject: `${subjects[i % 5]}${i >= 5 ? ` (${i})` : ""}`,
      date: nowSecs - i * 5400,
      seen: i > 3,
      flagged: i === 2,
      answered: i === 6,
      size: 4000 + i * 100,
      preview: "Olá! Segue o que combinamos. Qualquer dúvida, me avise que eu explico melhor.",
      hasAttachments: i % 4 === 1,
      messageId: `<m${1000 - i}@exemplo.com>`,
      cc: [],
    })),
  );
  // Uma conversa de 3 mensagens (spec 40): 993 → 997 → 1000.
  {
    const inbox = boxes.get("INBOX")!;
    const at = (uid: number) => inbox.find((m) => m.uid === uid)!;
    const chain = [993, 997, 1000];
    chain.forEach((uid, k) => {
      const m = at(uid);
      m.subject = k ? "Re: Orçamento do jardim" : "Orçamento do jardim";
      m.from = k === 1 ? { name: "Você", email: "voce@exemplo.com" } : { name: "Ana Souza", email: "contato0@exemplo.com" };
      if (k) {
        m.inReplyTo = `<m${chain[k - 1]}@exemplo.com>`;
        m.references = chain.slice(0, k).map((u) => `<m${u}@exemplo.com>`);
      }
    });
  }
  boxes.set(
    "Projetos",
    Array.from({ length: 3 }, (_, i) => ({
      uid: 50 - i,
      from: { name: "Equipe Papeo", email: "equipe@exemplo.com" },
      to: [{ name: "Você", email: "voce@exemplo.com" }],
      subject: `Etapa ${3 - i} do projeto`,
      date: nowSecs - i * 86400,
      seen: i === 2,
      flagged: false,
      answered: false,
      size: 3000,
      preview: "Resumo da etapa.",
      hasAttachments: false,
    })),
  );
  // Um rascunho guardado, para abrir de novo no editor (spec 18).
  boxes.set("Rascunhos", [
    {
      uid: 7,
      from: { name: "Você", email: "voce@exemplo.com" },
      to: [{ name: "Ana", email: "ana@exemplo.com" }],
      subject: "Proposta (rascunho)",
      date: nowSecs - 1800,
      seen: true,
      flagged: false,
      answered: false,
      size: 900,
      preview: "Oi, Ana! Segue a proposta",
      hasAttachments: false,
    },
  ]);
  // Relatórios de entrega (spec 61): um com cada resposta que o servidor
  // pode dar e um aviso de falha que chegou sem ter sido pedido.
  const reports = new Map<number, import("./api").MailDeliveryLine[]>([
    [
      994,
      [
        { recipient: "ana.souza@exemplo.com", action: "delivered", status: "2.0.0", detail: "" },
        { recipient: "carlos@empresa.com.br", action: "relayed", status: "2.0.0", detail: "" },
        { recipient: "equipe@lista.exemplo.com", action: "expanded", status: "2.0.0", detail: "" },
        { recipient: "dani@exemplo.org", action: "delayed", status: "4.4.1", detail: "" },
        { recipient: "ninguem@exemplo.com", action: "failed", status: "5.1.1", detail: "550 5.1.1 <ninguem@exemplo.com>: user unknown <b>x</b>" },
      ],
    ],
    [992, [{ recipient: "antigo@exemplo.com", action: "failed", status: "5.2.2", detail: "" }]],
  ]);
  {
    const inbox = boxes.get("INBOX")!;
    for (const [uid, lines] of reports) {
      const m = inbox.find((x) => x.uid === uid)!;
      const failed = lines.every((l) => l.action === "failed");
      m.from = { name: "Mail Delivery System", email: "mailer-daemon@exemplo.com" };
      m.subject = failed ? "Não entregue: Fotos da viagem" : "Relatório de entrega: Proposta revisada";
      m.preview = "This is the mail system at host mx.exemplo.com.";
      m.hasAttachments = false;
    }
  }
  const list = (folder: string) => boxes.get(folder) ?? [];
  // Confirmação de leitura (spec 56): duas mensagens da Caixa de Entrada a
  // pedem, uma delas para um endereço que não é o de quem escreveu.
  const receipts = new Map<number, string>([
    [998, "contato2@exemplo.com"],
    [996, "controle@outro-exemplo.com"],
  ]);
  const answered = new Set<string>();
  // Remetentes que pedem atenção (spec 70) e a resposta ao convite (spec 69).
  const odd = new Map<string, import("./api").MailSuspicion>([
    ["contato3@exemplo.com", { kind: "known", email: "ana.souza@exemplo.com" }],
    ["contato2@exemplo.com", { kind: "shown", email: "suporte@banco-exemplo.com" }],
  ]);
  let invited = "NEEDS-ACTION";
  const has = (text: string, part: string) => text.toLowerCase().includes(part.trim().toLowerCase());
  return {
    folders,
    messages: list,
    create(parent: string | null, name: string) {
      const path = parent ? `${parent}/${name}` : name;
      if (folders.some((f) => f.path === path)) throw "Já existe uma pasta com este nome.";
      const at = parent ? folders.findIndex((f) => f.path === parent) + 1 : folders.length;
      folders.splice(at, 0, { path, name, depth: path.split("/").length - 1, role: null });
      return path;
    },
    rename(from: string, name: string) {
      const to = [...from.split("/").slice(0, -1), name].join("/");
      if (folders.some((f) => f.path === to)) throw "Já existe uma pasta com este nome.";
      for (const f of folders) {
        if (f.path !== from && !f.path.startsWith(`${from}/`)) continue;
        const path = to + f.path.slice(from.length);
        const box = boxes.get(f.path);
        boxes.delete(f.path);
        if (box) boxes.set(path, box);
        if (f.path === from) f.name = name;
        f.path = path;
      }
      return to;
    },
    removeFolder(path: string) {
      if (folders.some((f) => f.path.startsWith(`${path}/`))) throw "Exclua antes as pastas que estão dentro desta.";
      boxes.set("Lixeira", [...list(path), ...list("Lixeira")]);
      boxes.delete(path);
      folders.splice(folders.findIndex((f) => f.path === path), 1);
    },
    empty(path: string, seen: import("./api").MailEmptying | null) {
      if (seen) boxes.set(path, list(path).filter((m) => m.uid > seen.last));
      return seen ?? { count: list(path).length, last: Math.max(0, ...list(path).map((m) => m.uid)), validity: 1 };
    },
    suspicion: (email: string) => odd.get(email) ?? null,
    trust: (email: string) => void odd.delete(email),
    invite(status: string) {
      invited = status;
    },
    /** Texto, filtro rápido e filtros da pesquisa (spec 66). */
    search(folder: string, args: Record<string, unknown>) {
      const q = String(args.query ?? "");
      const w = args.terms as import("./api").MailSearchTerms | null | undefined;
      const day = (secs: number) => {
        const d = new Date(secs * 1000);
        return new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 10);
      };
      const who = (a: MailAddr) => `${a.name} ${a.email}`;
      return list(folder).filter(
        (m) =>
          has(`${m.subject} ${m.from.name} ${m.preview}`, q) &&
          (args.filter !== "unread" || !m.seen) &&
          (args.filter !== "flagged" || m.flagged) &&
          (args.filter !== "attachments" || m.hasAttachments) &&
          (!w ||
            (has(who(m.from), w.from) &&
              has([...m.to, ...(m.cc ?? [])].map(who).join(" "), w.to) &&
              has(m.subject, w.subject) &&
              (!w.since || day(m.date) >= w.since) &&
              (!w.until || day(m.date) <= w.until))),
      );
    },
    apply(rules: import("./api").MailRule[]): import("./api").MailRuleRun {
      const run = { moved: 0, marked: 0, more: false, failed: [] as string[], unmarked: false, gone: [] as number[], validity: null as import("./api").MailValidity };
      for (const m of [...list("INBOX")]) {
        const r = rules.find(
          (x) =>
            has(`${m.from.name} ${m.from.email}`, x.from) &&
            has(m.to.map((a) => `${a.name} ${a.email}`).join(" "), x.to) &&
            has(m.subject, x.subject),
        );
        if (!r) continue;
        if (r.seen) m.seen = true;
        if (r.flagged) m.flagged = true;
        if (r.folder && !folders.some((f) => f.path === r.folder)) {
          if (!run.failed.includes(r.folder)) run.failed.push(r.folder);
          continue;
        }
        if (r.folder) {
          this.remove("INBOX", [m.uid]);
          run.gone.push(m.uid);
          boxes.set(r.folder, [m, ...list(r.folder)]);
          run.moved++;
        } else run.marked++;
      }
      return run;
    },
    /** Não lidas por pasta (spec 40), como o `STATUS` devolve. */
    counts(): import("./api").MailFolder[] {
      return folders.map((f) => ({
        ...f,
        unseen: f.role === "trash" || f.role === "drafts" || f.role === "all" ? null : list(f.path).filter((m) => !m.seen).length,
      }));
    },
    open(folder: string, uid: number): import("./api").MailMessage {
      const m = list(folder).find((x) => x.uid === uid);
      if (!m) throw "Mensagem não encontrada.";
      m.seen = true;
      return {
        uid,
        subject: m.subject,
        from: [m.from],
        to: m.to,
        cc: [],
        replyTo: [],
        date: m.date,
        messageId: `m${uid}@exemplo.com`,
        references: [],
        html:
          uid % 2 === 0
            ? `<div style="font-family:Georgia,serif"><h2 style="color:#2563eb">${m.subject}</h2><p>Olá!</p><p>Segue o que combinamos. <a href="https://example.com">Veja aqui</a>.</p><img src="https://example.com/logo.png" alt="logo"></div>`
            : null,
        hasRemote: uid % 2 === 0,
        invitation: uid===999 ? {title:"Revisão da proposta",location:"Sala 2",recurring:false,cancelled:false,
          start:"20270106T130000Z",end:"20270106T141500Z",zone:"",endZone:"",
          reply:{from:"voce@exemplo.com",organizer:"agenda@exemplo.com",status:invited}}:null,
        text: `Olá!\n\nSegue o que combinamos.\n\n${m.from.name}`,
        // Múltiplos de 3 têm também um vídeo grande (acima de 10 MB: não é
        // guardado para ler sem rede; encaminhar sem rede o mostra indisponível).
        attachments: m.hasAttachments
          ? [
              { index: 0, name: "proposta.pdf", mime: "application/pdf", size: 182_000 },
              ...(uid % 3 === 0 ? [{ index: 1, name: "apresentacao.mp4", mime: "video/mp4", size: 12_400_000 }] : []),
              // Gravação de voz (spec 59): ganha "Transcrever".
              ...(uid % 3 === 1 ? [{ index: 1, name: "recado da reunião.m4a", mime: "audio/mp4", size: 480_000 }] : []),
            ]
          : [],
        seen: true,
        flagged: m.flagged,
        receiptTo: folder === "INBOX" && !answered.has(`${folder}/${uid}`) ? (receipts.get(uid) ?? null) : null,
        ...(folder === "INBOX" && reports.has(uid) ? { delivery: reports.get(uid) } : {}),
      };
    },
    /** Como o backend: `null`, respondida agora; texto, já estava. */
    receipt(folder: string, uid: number): string | null {
      const k = `${folder}/${uid}`;
      if (folder !== "INBOX" || !receipts.has(uid)) return "Esta mensagem não pede confirmação de leitura.";
      if (answered.has(k)) return "Esta confirmação de leitura já foi respondida.";
      answered.add(k);
      return null;
    },
    flag(folder: string, uids: number[], flag: string, on: boolean) {
      for (const m of list(folder)) {
        if (!uids.includes(m.uid)) continue;
        if (flag === "seen") m.seen = on;
        if (flag === "flagged") m.flagged = on;
      }
    },
    remove(folder: string, uids: number[]) {
      boxes.set(
        folder,
        list(folder).filter((m) => !uids.includes(m.uid)),
      );
    },
  };
}
