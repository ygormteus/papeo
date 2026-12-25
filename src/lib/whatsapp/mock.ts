// WhatsApp no leitor do Papeo (spec 52) para `pnpm dev` no navegador:
// conversas de exemplo, vinculação simulada (QR que "é escaneado" em
// alguns segundos) e eventos como os do backend. Nunca entra no app.
import { emit } from "@tauri-apps/api/event";
import type {
  SpeechState,
  WaCallLine,
  WaCallState,
  WaLiveCall,
  WaRing,
  WaChannel,
  WaChannelAction,
  WaChannelPost,
  WaChat,
  WaChatAction,
  WaChatChange,
  WaCommunity,
  WaCommunityGroup,
  WaFound,
  WaStatusAuthor,
  WaStatusItem,
  WaStatusPost,
  WaGroupSettings,
  WaLabel,
  WaLink,
  WaMemberAction,
  WaMemberFailure,
  WaMsg,
  WaMsgAction,
  WaParticipant,
  WaProfileChange,
} from "../api";

const QR_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/>' +
  '<path d="M4,4h7v7h-7zM5,5v5h5v-5zM6,6h3v3h-3zM18,4h7v7h-7zM19,5v5h5v-5zM20,6h3v3h-3zM4,18h7v7h-7zM5,19v5h5v-5zM6,20h3v3h-3zM13,4h1v1h-1zM14,6h2v1h-2zM12,9h1v2h-1zM13,13h3v1h-3zM16,15h2v2h-2zM19,13h1v3h-1zM21,17h3v1h-3zM13,19h2v2h-2zM17,20h1v4h-1zM20,21h4v1h-4zM14,23h2v1h-2z" fill="#000"/></svg>';
const QR = `data:image/svg+xml;base64,${btoa(QR_SVG)}`;

// Miniatura JPEG 1×1 cinza (base64).
const THUMB =
  "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AKp//2Q==";

type StoredLabel = Pick<WaLabel, "key" | "chat" | "name" | "note" | "at" | "msg" | "audio">;

type Account = {
  link: WaLink;
  chats: WaChat[];
  msgs: Map<string, WaMsg[]>;
  /** Contatos bloqueados e grupos de que saiu (R49). */
  blocked?: Set<string>;
  left?: Set<string>;
  timer?: ReturnType<typeof setTimeout>;
  /** "Trancadas" aberta até (ms). */
  lockedOpen?: number;
  /** Etiquetas em mensagens (spec 57): o que fica gravado. */
  labels?: StoredLabel[];
  /** Etapa 6: participantes e configurações dos grupos, meu perfil e
   * pedidos para entrar (R53–R58). */
  members?: Map<string, WaParticipant[]>;
  settings?: Map<string, WaGroupSettings>;
  profile?: { name: string; about: string; photo: string | null };
  requests?: Map<string, { jid: string; name: string | null; phone: string | null; at: number }[]>;
  invite?: Map<string, string>;
  about?: Map<string, string>;
  photos?: Map<string, string>;
  /** Etapa 7: status, canais e comunidades (R60–R66). */
  stories?: { authors: WaStatusAuthor[]; mine: WaStatusItem[] };
  channels?: WaChannel[];
  posts?: Map<string, WaChannelPost[]>;
  community?: Map<string, WaCommunityGroup[]>;
};

const SEM_PERMISSAO = "O WhatsApp recusou: not-authorized";

/** Como o app confirma a identidade e se está bloqueado (do `devMock`). */
export type WaMockLock = () => { method: "pin" | "system" | "none"; pin: string | null; locked: boolean };

const NO_METHOD = "Este computador não tem Touch ID, senha do sistema nem Windows Hello. Crie um PIN do Papeo.";

/** Áudio WAV de 1 s em silêncio (para o "tocar" do mock). */
function silentWav(): string {
  const rate = 8000;
  const n = rate;
  const buf = new DataView(new ArrayBuffer(44 + n));
  const text = (at: number, s: string) => [...s].forEach((c, i) => buf.setUint8(at + i, c.charCodeAt(0)));
  text(0, "RIFF");
  buf.setUint32(4, 36 + n, true);
  text(8, "WAVEfmt ");
  buf.setUint32(16, 16, true);
  buf.setUint16(20, 1, true);
  buf.setUint16(22, 1, true);
  buf.setUint32(24, rate, true);
  buf.setUint32(28, rate, true);
  buf.setUint16(32, 1, true);
  buf.setUint16(34, 8, true);
  text(36, "data");
  buf.setUint32(40, n, true);
  for (let i = 0; i < n; i++) buf.setUint8(44 + i, 128);
  let bin = "";
  new Uint8Array(buf.buffer).forEach((b) => (bin += String.fromCharCode(b)));
  return `data:audio/wav;base64,${btoa(bin)}`;
}

/** Foto de perfil de exemplo (círculo colorido com a inicial). */
/** "Foto" baixada no mock: um degradê com o id. */
function photoSvg(id: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 90"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f59e0b"/><stop offset="1" stop-color="#0f766e"/></linearGradient></defs><rect width="120" height="90" fill="url(#g)"/><text x="60" y="52" font-size="14" text-anchor="middle" fill="#fff" font-family="sans-serif">${id}</text></svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

function avatarSvg(letter: string, color: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect width="40" height="40" fill="${color}"/><text x="20" y="26" font-size="18" text-anchor="middle" fill="#fff" font-family="sans-serif">${letter}</text></svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

const now = () => Math.floor(Date.now() / 1000);

function sample(): { chats: WaChat[]; msgs: Map<string, WaMsg[]>; labels: StoredLabel[] } {
  const t = now();
  const ana = "5511987654321@s.whatsapp.net";
  const fam = "120363000000000001@g.us";
  const leo = "5521912345678@s.whatsapp.net";
  const condo = "120363000000000002@g.us";
  const marcos = "5511955554444@s.whatsapp.net";
  const msgs = new Map<string, WaMsg[]>();
  const filler = (from: number, to: number, base: number): WaMsg[] =>
    Array.from({ length: to - from + 1 }, (_, k) => ({
      id: `F${from + k}`,
      fromMe: k % 3 === 0,
      ts: base + (from + k) * 60,
      kind: "text",
      text: `Mensagem ${from + k}`,
    }));
  msgs.set(ana, [
    ...filler(1, 60, t - 86400 * 2),
    { id: "A1", fromMe: false, ts: t - 3600, kind: "text", text: "Oi! Você viu o orçamento?" },
    { id: "A2", fromMe: true, ts: t - 3500, kind: "text", text: "Vi sim, mando as fotos já", reactions: [{ sender: ana, emoji: "👍" }], starred: true, status: "read" },
    { id: "A3", fromMe: true, ts: t - 3400, kind: "image", text: "Sala pronta", thumb: THUMB, hasMedia: true, mime: "image/jpeg", size: 284000, width: 1280, height: 960, status: "delivered" },
    {
      id: "A4",
      fromMe: false,
      ts: t - 600,
      kind: "text",
      text: "Ficou ótimo! https://exemplo.com.br/orcamento",
      quote: { id: "A3", text: "Sala pronta", kind: "image" },
      link: { url: "https://exemplo.com.br/orcamento", title: "Orçamento da reforma", description: "Itens, prazos e valores da sala e da cozinha.", thumb: THUMB },
    },
    { id: "A41", fromMe: false, ts: t - 500, kind: "location", text: "Loja de tintas", geo: { lat: -23.5617, lng: -46.6559, name: "Loja de tintas", address: "Av. Paulista, 1000 — São Paulo" } },
    { id: "A42", fromMe: false, ts: t - 450, kind: "image", viewOnce: true, width: 800, height: 600 },
    { id: "A5", fromMe: false, ts: t - 300, kind: "voice", seconds: 14, hasMedia: true, mime: "audio/ogg" },
    { id: "A6", fromMe: false, ts: t - 120, kind: "document", fileName: "orcamento-final.pdf", size: 120000, hasMedia: true, mime: "application/pdf" },
  ]);
  msgs.set(fam, [
    { id: "G1", fromMe: false, sender: "5511900000001@s.whatsapp.net", senderName: "Mãe", ts: t - 7200, kind: "text", text: "Almoço no domingo?" },
    { id: "G2", fromMe: false, sender: "5511900000002@s.whatsapp.net", senderName: "Pedro", ts: t - 7100, kind: "text", text: "Eu vou!", edited: true },
    { id: "G3", fromMe: false, sender: "5511900000002@s.whatsapp.net", senderName: "Pedro", ts: t - 7000, kind: "text", revoked: true },
    { id: "G4", fromMe: true, ts: t - 6900, kind: "text", text: "Levo a sobremesa 🍰", status: "sent" },
    // Foto sem miniatura embutida (R39): aparece pela imagem baixada.
    { id: "G5", fromMe: false, sender: "5511900000002@s.whatsapp.net", senderName: "Pedro", ts: t - 6800, kind: "image", hasMedia: true, mime: "image/jpeg", size: 1200000, width: 900, height: 1200 },
    { id: "G6", fromMe: false, sender: "5511900000001@s.whatsapp.net", senderName: "Mãe", ts: t - 6750, kind: "text", text: "Receita do bolo: 3 ovos, 2 xícaras de farinha", forwarded: true },
    {
      id: "G7",
      fromMe: false,
      sender: "5511900000002@s.whatsapp.net",
      senderName: "Pedro",
      ts: t - 6740,
      kind: "text",
      text: "@5511900000001 pode trazer o bolo?",
      mentions: [{ jid: "5511900000001@s.whatsapp.net", name: "Mãe" }],
    },
    {
      id: "G8",
      fromMe: false,
      sender: "5511900000001@s.whatsapp.net",
      senderName: "Mãe",
      ts: t - 6730,
      kind: "poll",
      text: "Que horas o almoço?",
      poll: {
        options: ["12h", "13h", "14h"],
        selectable: 1,
        votes: [
          { voter: "5511900000001@s.whatsapp.net", options: ["13h"] },
          { voter: "5511900000002@s.whatsapp.net", options: ["12h"] },
        ],
      },
    },
  ]);
  msgs.set(condo, [
    { id: "C1", fromMe: false, sender: "5511900000003@s.whatsapp.net", senderName: "Síndica", ts: t - 86400, kind: "text", text: "Reunião na quinta às 19h" },
    { id: "C2", fromMe: false, sender: "5511900000004@s.whatsapp.net", senderName: "Zelador", ts: t - 80000, kind: "text", text: "Água desligada amanhã cedo" },
  ]);
  msgs.set(marcos, [{ id: "M1", fromMe: false, ts: t - 5000, kind: "text", text: "Assunto reservado, te ligo depois" }]);
  msgs.set(leo, [
    { id: "L0", fromMe: false, ts: t - 86400 * 3 - 60, kind: "contact", text: "Carla Dias", cards: [{ name: "Carla Dias", phones: [{ number: "+55 11 91234-5678", wa: "5511912345678" }, { number: "+55 11 3333-4444" }] }] },
    { id: "L1", fromMe: false, ts: t - 86400 * 3, kind: "sticker", hasMedia: true },
  ]);
  const last = (chat: string): WaChat["last"] => {
    const m = msgs.get(chat)!.at(-1)!;
    return { kind: m.kind, text: m.text ?? "", fromMe: m.fromMe, senderName: m.senderName, fileName: m.fileName, revoked: m.revoked };
  };
  // Etiquetas de exemplo (spec 57): um áudio da conversa, um texto do
  // grupo com anotação, uma mensagem que já saiu do histórico (só a cópia,
  // com o áudio) e uma numa conversa trancada.
  const labels: StoredLabel[] = [
    { key: "a".repeat(32), chat: ana, name: "ISS", at: t - 200, msg: { id: "A5", fromMe: false, ts: t - 300, kind: "voice", seconds: 14, mime: "audio/ogg" }, audio: true },
    { key: "b".repeat(32), chat: fam, name: "Folha de pagamento", note: "Conferir com o RH antes do dia 5.", at: t - 6900, msg: { id: "G1", fromMe: false, sender: "5511900000001@s.whatsapp.net", senderName: "Mãe", ts: t - 7200, kind: "text", text: "Almoço no domingo?" } },
    { key: "c".repeat(32), chat: ana, name: "ISS", note: "Guia de outubro.", at: t - 86400 * 40, msg: { id: "ANTIGA1", fromMe: false, ts: t - 86400 * 41, kind: "voice", seconds: 42, mime: "audio/ogg" }, audio: true },
    { key: "d".repeat(32), chat: marcos, name: "Reservado", at: t - 4000, msg: { id: "M1", fromMe: false, ts: t - 5000, kind: "text", text: "Assunto reservado, te ligo depois" } },
  ];
  return {
    msgs,
    labels,
    chats: [
      { id: ana, name: "Ana Souza", phone: "+5511987654321", group: false, ts: t - 120, unread: 3, muted: false, last: last(ana), archived: false, locked: false, markedUnread: false },
      { id: fam, name: "Família", phone: null, group: true, ts: t - 6750, unread: 0, muted: true, last: last(fam), archived: false, pinned: t - 86400, locked: false, markedUnread: false },
      { id: leo, name: null, phone: "+5521912345678", group: false, ts: t - 86400 * 3, unread: 0, muted: false, last: last(leo), archived: false, locked: false, markedUnread: false, ephemeral: 7 * 86400 },
      { id: condo, name: "Condomínio Jardins", phone: null, group: true, ts: t - 80000, unread: 2, muted: false, last: last(condo), archived: true, locked: false, markedUnread: false },
      { id: marcos, name: "Marcos Lima", phone: "+5511955554444", group: false, ts: t - 5000, unread: 1, muted: false, last: last(marcos), archived: false, locked: true, markedUnread: false },
    ],
  };
}

/** Comandos `wa_*` do mock. `setStatus` muda o `mailStatus` da conta. */
export function createWaMock(setStatus: (id: string, state: string) => void, lock: WaMockLock) {
  const accounts = new Map<string, Account>();
  const demo = new URLSearchParams(location.search);
  let refuseCleanup = demo.has("waFalhaAoLimpar");
  const cleanupError = "A desvinculação não terminou. O vínculo pode continuar ativo. Verifique o disco, tente desvincular novamente e confira Aparelhos conectados no celular.";
  const get = (id: string): Account => {
    let a = accounts.get(id);
    if (!a) {
      // Contas da demonstração já vêm vinculadas; as novas, não.
      const linked = id === "svc-h";
      a = { link: { phase: linked ? "connected" : "unlinked", expired: false, loggedOut: false }, chats: [], msgs: new Map() };
      if (linked && demo.has("waLimpezaPendente")) {
        a.link.phase = "unavailable";
        a.link.error = cleanupError;
      } else if (linked && demo.has("waIndisponivel")) {
        a.link.phase = "unavailable";
        a.link.error = "Não foi possível ler o índice protegido do WhatsApp. Verifique o disco e reabra o Papeo.";
      } else if (linked && demo.has("waInterrompido")) {
        a.link.phase = "interrupted";
      } else if (linked) Object.assign(a, sample());
      accounts.set(id, a);
    }
    return a;
  };
  const push = (id: string, a: Account) => void emit("papeo://wa-state", { id, link: a.link });
  // "Trancadas" (R28): aberta por 10 min; fecha quando o app bloqueia.
  const lockedOpen = (a: Account) => {
    if (lock().locked) a.lockedOpen = 0;
    return (a.lockedOpen ?? 0) > Date.now();
  };
  const guard = (a: Account, chat: string) => {
    if (a.chats.some((c) => c.id === chat && c.locked) && !lockedOpen(a)) throw 'Conversa trancada. Abra "Trancadas" para ver.';
  };
  // Etiquetas (spec 57): a visão para a tela e os avisos de mudança.
  const labelView = (a: Account, l: StoredLabel): WaLabel => {
    const c = a.chats.find((x) => x.id === l.chat);
    const audioKind = l.msg.kind === "voice" || l.msg.kind === "audio";
    return {
      ...structuredClone(l),
      chatName: c?.name ?? c?.phone ?? "",
      group: !!c?.group,
      locked: !!c?.locked,
      audioMissing: audioKind && !l.msg.revoked && !l.audio,
    };
  };
  const labelCopy = (m: WaMsg): WaMsg => ({
    id: m.id,
    fromMe: m.fromMe,
    sender: m.sender,
    senderName: m.senderName,
    ts: m.ts,
    kind: m.kind,
    text: m.text ? [...m.text].slice(0, 4000).join("") : undefined,
    fileName: m.fileName,
    mime: m.mime,
    size: m.size,
    seconds: m.seconds,
    edited: m.edited,
    revoked: m.revoked,
    forwarded: m.forwarded,
    mentions: m.mentions,
    transcript: m.transcript,
  });
  const labelsChanged = (id: string) => void emit("papeo://wa-labels", { id });
  /** A mensagem mudou (editada, apagada para todos): a cópia acompanha. */
  const syncLabel = (id: string, a: Account, chat: string, m: WaMsg) => {
    const l = a.labels?.find((x) => x.chat === chat && x.msg.id === m.id);
    if (!l) return;
    l.msg = labelCopy(m);
    if (m.revoked) l.audio = false;
    labelsChanged(id);
  };
  const dropLabels = (id: string, a: Account, keep: (l: StoredLabel) => boolean) => {
    const before = a.labels?.length ?? 0;
    a.labels = (a.labels ?? []).filter(keep);
    if (a.labels.length !== before) labelsChanged(id);
  };
  const lastOf = (a: Account, chat: string): WaChat["last"] => {
    const m = a.msgs.get(chat)?.at(-1);
    return m ? { kind: m.kind, text: m.text ?? "", fromMe: m.fromMe, senderName: m.senderName, fileName: m.fileName, revoked: m.revoked } : null;
  };

  // Etapa 6: participantes e configurações dos grupos de exemplo.
  const membersOf = (a: Account, chat: string): WaParticipant[] => {
    a.members ??= new Map();
    if (!a.members.has(chat)) {
      const fam = chat === "120363000000000001@g.us";
      a.members.set(chat, [
        { jid: "5511999990000@s.whatsapp.net", phone: "+5511999990000", name: null, admin: fam, me: true },
        { jid: "5511900000001@s.whatsapp.net", phone: "+5511900000001", name: "Mãe", admin: true, owner: true },
        { jid: "5511900000002@s.whatsapp.net", phone: "+5511900000002", name: "Pedro", admin: false },
        { jid: "5511900000005@s.whatsapp.net", phone: "+5511900000005", name: null, admin: false },
      ]);
    }
    return a.members.get(chat)!;
  };
  const settingsOf = (a: Account, chat: string): WaGroupSettings => {
    a.settings ??= new Map();
    if (!a.settings.has(chat)) {
      const fam = chat === "120363000000000001@g.us";
      a.settings.set(chat, { announce: false, locked: !fam, approval: fam, admin: fam, size: 0, ephemeral: 0 });
    }
    return a.settings.get(chat)!;
  };
  const canEdit = (a: Account, chat: string) => {
    const s = settingsOf(a, chat);
    return s.admin || !s.locked;
  };
  const asJid = (raw: string): string | null => {
    if (raw.includes("@")) return /^\d{5,20}@(s\.whatsapp\.net|lid)$/.test(raw) ? raw : null;
    const d = raw.replace(/\D/g, "");
    return d.length >= 8 && d.length <= 15 ? `${d}@s.whatsapp.net` : null;
  };
  const nameOf = (a: Account, jid: string) => a.chats.find((c) => c.id === jid)?.name ?? null;

  // Etapa 7: status (Ana e Marcos, que está trancado), um canal e uma
  // comunidade de exemplo (R60–R66).
  const ANA = "5511987654321@s.whatsapp.net";
  const MARCOS = "5511955554444@s.whatsapp.net";
  const LEO = "5521912345678@s.whatsapp.net";
  const NEWS = "120363999999999001@newsletter";
  const RECEITAS = "120363999999999002@newsletter";
  const BAIRRO = "120363888888888001@g.us";
  const storiesOf = (a: Account) => {
    if (!a.stories) {
      const t = Math.floor(Date.now() / 1000);
      const item = (id: string, ts: number, extra: Partial<WaStatusItem>): WaStatusItem => ({
        id,
        fromMe: false,
        ts,
        kind: "text",
        seen: false,
        ...extra,
      });
      a.stories = {
        authors: [
          {
            jid: ANA,
            name: "Ana Souza",
            phone: "+5511987654321",
            unseen: 2,
            last: t - 600,
            items: [
              item("st-a1", t - 7200, { kind: "text", text: "Bom dia! ☀️", background: "#c2185b" }),
              item("st-a2", t - 600, {
                kind: "image",
                text: "Vista da janela",
                hasMedia: true,
                thumb: THUMB,
                width: 120,
                height: 90,
              }),
            ],
          },
          {
            jid: LEO,
            name: "Leo",
            phone: "+5521912345678",
            unseen: 0,
            last: t - 30000,
            items: [item("st-l1", t - 30000, { kind: "text", text: "Feriado chegando", background: "#283593", seen: true })],
          },
          {
            jid: MARCOS,
            name: "Marcos Lima",
            phone: "+5511955554444",
            unseen: 1,
            last: t - 900,
            items: [item("st-m1", t - 900, { kind: "text", text: "Status de conversa trancada", background: "#455a64" })],
          },
        ],
        mine: [
          {
            id: "st-me1",
            fromMe: true,
            ts: t - 3600,
            kind: "text",
            text: "Trabalhando no Papeo",
            background: "#1e6e4f",
            seen: true,
            deletable: true,
            viewers: [{ jid: ANA, name: "Ana Souza", at: t - 1800 }],
          },
        ],
      };
    }
    return a.stories;
  };
  const channelsOf = (a: Account) =>
    (a.channels ??= [
      { jid: NEWS, name: "Papeo Notícias", description: "Novidades do Papeo.", subscribers: 12840, verified: true, muted: false, role: "subscriber" },
      { jid: RECEITAS, name: "Receitas da Vó", description: null, subscribers: 321, verified: false, muted: true, role: "subscriber" },
    ]);
  const postsOf = (a: Account, channel: string) => {
    a.posts ??= new Map();
    if (!a.posts.has(channel)) {
      const t = Math.floor(Date.now() / 1000);
      const list: WaChannelPost[] = [];
      for (let i = 0; i < 45; i++) {
        list.push({
          id: `cp-${channel}-${i}`,
          serverId: 100 + i,
          fromMe: false,
          ts: t - (45 - i) * 3600,
          kind: "text",
          text: `Publicação ${i + 1} do canal.`,
          counts: i % 3 === 0 ? [{ emoji: "👍", count: 12 + i }, { emoji: "❤️", count: 4 }] : [],
          myReaction: null,
        });
      }
      list.push({
        id: `cp-${channel}-img`,
        serverId: 150,
        fromMe: false,
        ts: t - 1200,
        kind: "image",
        text: "Foto nova",
        hasMedia: true,
        thumb: THUMB,
        width: 120,
        height: 90,
        counts: [{ emoji: "😮", count: 3 }],
        myReaction: null,
      });
      list.push({
        id: `cp-${channel}-poll`,
        serverId: 151,
        fromMe: false,
        ts: t - 600,
        kind: "poll",
        text: "Qual recurso você quer?",
        poll: { options: ["Status", "Canais", "Comunidades"], selectable: 1, votes: [] },
        pollCounts: [40, 25, 10],
        counts: [],
        myReaction: null,
      });
      a.posts.set(channel, list);
    }
    return a.posts.get(channel)!;
  };
  const communityOf = (a: Account) => {
    a.community ??= new Map([
      [
        BAIRRO,
        [
          { jid: "120363888888888002@g.us", name: "Avisos do Bairro", size: 210, announcement: true, member: true },
          { jid: "120363000000000002@g.us", name: "Condomínio Jardins", size: 48, announcement: false, member: true },
          { jid: "120363888888888003@g.us", name: "Feira de domingo", size: 35, announcement: false, member: false },
          { jid: "120363888888888004@g.us", name: "Segurança", size: 80, announcement: false, member: false },
        ],
      ],
    ]);
    return a.community;
  };

  // ---- Mensagens antigas do celular (spec 54): cada conversa tem mais 120
  // no "celular", em lotes de até 50 (uma foto a cada 10); `?celular=mudo`
  // não responde.
  const OLDER_ON_PHONE = 120;
  const olderSent = new Map<string, number>();

  // ---- Chamadas (spec 53): uma por vez; `?chamada` (ou `?chamada=video`)
  // faz a Ana ligar 2 s depois da primeira leitura da conta conectada;
  // `?chamada=duas`, também o Marcos 1 s depois.
  const calls: { ringing: WaRing[]; live: (WaLiveCall & { at: number; talkedAt: number | null }) | null } = { ringing: [], live: null };
  const callTimers: ReturnType<typeof setTimeout>[] = [];
  let rang = false;
  let micFrames = 0;
  // `?chamada=viva`: a janela "recarregou" com uma chamada em curso (o som
  // dela ficou na página anterior).
  if (new URLSearchParams(location.search).get("chamada") === "viva") {
    rang = true;
    const ana = "5511987654321@s.whatsapp.net";
    calls.live = { id: "svc-h", call: "VIVA", chat: ana, name: "Ana Souza", fromMe: false, muted: false, state: { state: "active" }, talkedSecs: 5, at: Date.now() - 5000, talkedAt: Date.now() - 5000 };
  }
  const callChanged = (id: string, state?: WaCallState) => void emit("papeo://wa-call", state ? { id, state } : { id });
  const callLine = (id: string, chat: string, callId: string, line: WaCallLine, fromMe: boolean) => {
    const a = get(id);
    const msg: WaMsg = { id: `call:${callId}`, fromMe, ts: now(), kind: "other", text: "", call: line };
    a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), msg]);
    const c = a.chats.find((x) => x.id === chat);
    if (c) {
      Object.assign(c, { ts: msg.ts, last: { kind: "other", text: "", fromMe, call: line } });
      if (line.outcome === "missed" && !fromMe) c.unread += 1;
    }
    void emit("papeo://wa-message", { id, chat, msg: structuredClone(msg) });
    void emit("papeo://wa-chats", { id });
  };
  const ring = (id: string, video: boolean, chat = "5511987654321@s.whatsapp.net", name = "Ana Souza") => {
    const call: WaRing = { id, account: "WhatsApp", call: `R${Date.now()}`, chat, name, locked: false, video, group: false, answerable: !video, ts: now() };
    calls.ringing.push(call);
    callChanged(id);
    // Ninguém atende em 60 s: perdida.
    callTimers.push(
      setTimeout(() => {
        if (!calls.ringing.some((r) => r.call === call.call)) return;
        calls.ringing = calls.ringing.filter((r) => r.call !== call.call);
        callLine(id, chat, call.call, { outcome: "missed", video }, false);
        callChanged(id);
      }, 60_000),
    );
  };
  const goLive = (state: WaCallState) => {
    const l = calls.live;
    if (!l) return;
    l.state = state;
    if (state.state === "active" && l.talkedAt === null) l.talkedAt = Date.now();
    callChanged(l.id, state);
  };
  const liveView = (): WaLiveCall | null => {
    const l = calls.live;
    if (!l) return null;
    const { at: _at, talkedAt, ...view } = l;
    return { ...view, talkedSecs: talkedAt === null ? null : Math.floor((Date.now() - talkedAt) / 1000) };
  };
  const callCmd = (cmd: string, args: Record<string, unknown>): unknown => {
    switch (cmd) {
      case "wa_calls": {
        // Bloqueado: só o bastante para desligar (como o backend).
        const live = liveView();
        // Como o backend: a mais nova primeiro.
        if (!lock().locked) return { ringing: structuredClone(calls.ringing).reverse(), live };
        return { ringing: [], live: live && { ...live, name: null, chat: "" } };
      }
      case "wa_call_accept": {
        const r = calls.ringing.find((x) => x.id === args.id && x.call === args.call);
        if (!r) throw "A chamada já parou de tocar.";
        if (!r.answerable) throw "Atenda chamada de vídeo ou em grupo pelo site ou pelo celular.";
        if (calls.live) throw "Já há uma chamada em andamento.";
        calls.ringing = calls.ringing.filter((x) => x !== r);
        calls.live = { id: r.id, call: r.call, chat: r.chat, name: r.name, fromMe: false, muted: false, state: { state: "connecting" }, talkedSecs: null, at: Date.now(), talkedAt: null };
        callTimers.push(setTimeout(() => goLive({ state: "active" }), 700));
        callChanged(r.id);
        return liveView();
      }
      case "wa_call_start": {
        const chat = String(args.chat);
        if (calls.live) throw "Já há uma chamada em andamento.";
        if (chat.endsWith("@g.us")) throw "Só dá para ligar para uma pessoa.";
        const a = get(String(args.id));
        const c = a.chats.find((x) => x.id === chat);
        const callId = `O${Date.now()}`;
        calls.live = { id: String(args.id), call: callId, chat, name: c?.name ?? c?.phone ?? null, fromMe: true, muted: false, state: { state: "calling" }, talkedSecs: null, at: Date.now(), talkedAt: null };
        callTimers.push(setTimeout(() => goLive({ state: "ringing" }), 800));
        callTimers.push(setTimeout(() => goLive({ state: "active" }), 2500));
        callChanged(String(args.id));
        return liveView();
      }
      case "wa_call_reject": {
        const r = calls.ringing.find((x) => x.id === args.id && x.call === args.call);
        if (!r) throw "A chamada já parou de tocar.";
        calls.ringing = calls.ringing.filter((x) => x !== r);
        callLine(r.id, r.chat, r.call, { outcome: "rejected", video: r.video }, false);
        callChanged(r.id);
        return undefined;
      }
      case "wa_call_end": {
        const l = calls.live;
        if (!l) return undefined;
        calls.live = null;
        const secs = l.talkedAt === null ? undefined : Math.max(1, Math.round((Date.now() - l.talkedAt) / 1000));
        const outcome = secs ? "talked" : l.fromMe ? "unanswered" : "missed";
        callLine(l.id, l.chat, l.call, { outcome, secs }, l.fromMe);
        callChanged(l.id, { state: "ended", talked: !!secs });
        return undefined;
      }
      case "wa_call_mute":
        if (!calls.live) throw "A chamada terminou.";
        calls.live.muted = !!args.muted;
        callChanged(calls.live.id);
        return undefined;
      default:
        throw `wa mock: comando desconhecido ${cmd}`;
    }
  };
  // Para a conferência no navegador: blocos do microfone recebidos.
  (globalThis as { __waMicFrames?: () => number }).__waMicFrames = () => micFrames;

  // Transcrição local de áudio (spec 58). `?transcricao=base` (ou `small`)
  // começa com o modelo instalado; `?transcricao=falha` faz o download parar
  // no meio. O "download" leva uns segundos e a transcrição devolve uma fala
  // de exemplo.
  const SPEECH_MODELS: SpeechState["models"] = [
    { id: "base", bytes: 292_886_385, memory: 600 * 1024 * 1024 },
    { id: "small", bytes: 969_477_513, memory: 1900 * 1024 * 1024 },
  ];
  const speechParam = new URLSearchParams(location.search).get("transcricao");
  const speech: SpeechState = {
    models: SPEECH_MODELS,
    installed: SPEECH_MODELS.some((m) => m.id === speechParam) ? speechParam : null,
    download: null,
    partial: null,
    error: null,
    busy: false,
  };
  let speechTimer: ReturnType<typeof setInterval> | undefined;
  const speechChanged = () => void emit("papeo://speech", structuredClone(speech));
  const speechCmd = (cmd: string, args: Record<string, unknown>): unknown => {
    switch (cmd) {
      case "speech_state":
        return structuredClone(speech);
      case "speech_download": {
        const model = SPEECH_MODELS.find((m) => m.id === args.model);
        if (!model) throw "Modelo desconhecido.";
        if (speech.installed === model.id) return undefined;
        if (speech.download) throw "Já há um download de modelo em andamento.";
        const from = speech.partial?.model === model.id ? speech.partial.done : 0;
        Object.assign(speech, { download: { model: model.id, done: from, total: model.bytes }, partial: null, error: null });
        speechChanged();
        speechTimer = setInterval(() => {
          const d = speech.download;
          if (!d) return clearInterval(speechTimer);
          d.done = Math.min(d.total, d.done + Math.ceil(d.total / 8));
          if (speechParam === "falha" && d.done > d.total / 2 && from === 0) {
            clearInterval(speechTimer);
            Object.assign(speech, { download: null, partial: { ...d }, error: "O download do modelo parou (HTTP 503). Tente de novo: ele continua de onde parou." });
          } else if (d.done >= d.total) {
            clearInterval(speechTimer);
            Object.assign(speech, { download: null, installed: model.id });
          }
          speechChanged();
        }, 400);
        return undefined;
      }
      case "speech_download_cancel":
        clearInterval(speechTimer);
        Object.assign(speech, { download: null, partial: null, error: null });
        speechChanged();
        return undefined;
      case "speech_remove":
        if (speech.busy) throw "Espere a transcrição em andamento terminar.";
        Object.assign(speech, { installed: null, partial: null });
        speechChanged();
        return undefined;
    }
    throw `comando sem mock: ${cmd}`;
  };
  const HEARD: Record<string, string> = {
    A5: "Oi, tudo bem? A guia do ISS de março vence no dia dez. Consegue me mandar o comprovante até sexta?",
    ANTIGA1: "Segue a guia do ISS de outubro. Qualquer dúvida sobre o valor, me liga depois do almoço.",
  };
  let hearCancel: (() => void) | null = null;

  // Arquivo de áudio do Talk ou anexo de e-mail (spec 59): a mesma vez de
  // transcrever, com o andamento e o fim só para a janela que pediu.
  // Cancelar tem dono (o número do pedido): não atinge o WhatsApp nem
  // outro pedido, e vale mesmo se chegar antes de a vez começar.
  let fileTicket = 0;
  let fileCancel: (() => void) | null = null;
  const dropped = new Set<number>();
  const hearFile = (ticket: number): Promise<string> => {
    if (dropped.delete(ticket)) throw "Transcrição cancelada.";
    if (!speech.installed) throw "Baixe um modelo em Configurações → Transcrição de áudio para transcrever.";
    if (speech.busy) throw "Já há uma transcrição em andamento. Espere ela terminar.";
    speech.busy = true;
    speechChanged();
    return new Promise<string>((resolve, reject) => {
      const total = 2;
      let done = 0;
      fileTicket = ticket;
      const end = () => {
        fileCancel = null;
        fileTicket = 0;
        speech.busy = false;
        speechChanged();
        void emit("papeo://transcribe", { ticket, end: true });
      };
      // Zeros enquanto o arquivo é buscado.
      void emit("papeo://transcribe", { ticket, done: 0, total: 0 });
      const timer = setInterval(() => {
        if (done < total) {
          void emit("papeo://transcribe", { ticket, done, total });
          done += 1;
          return;
        }
        clearInterval(timer);
        end();
        resolve("Oi, pessoal. Segue o resumo da reunião de hoje: o fechamento da folha fica para quinta e o envio das guias para sexta.");
      }, 700);
      fileCancel = () => {
        clearInterval(timer);
        end();
        reject("Transcrição cancelada.");
      };
    });
  };

  return (cmd: string, raw: unknown): unknown => {
    if (cmd.startsWith("speech_")) return speechCmd(cmd, (raw ?? {}) as Record<string, unknown>);
    if (cmd === "talk_transcribe" || cmd === "mail_transcribe") return hearFile(Number((raw as { ticket?: number }).ticket));
    if (cmd === "transcribe_cancel") {
      const ticket = Number((raw as { ticket?: number }).ticket);
      if (fileCancel && fileTicket === ticket) fileCancel();
      else dropped.add(ticket);
      return undefined;
    }
    if (cmd === "wa_transcribe_cancel") {
      hearCancel?.();
      return undefined;
    }
    if (cmd === "wa_call_mic") {
      // Corpo cru: blocos de 960 amostras `i16` (1920 bytes cada).
      const n = raw instanceof Uint8Array ? raw.byteLength : 0;
      if (!n || n % 1920 !== 0) throw "Áudio inválido.";
      if (calls.live) micFrames += n / 1920;
      return undefined;
    }
    if (cmd === "wa_calls" || cmd.startsWith("wa_call_")) return callCmd(cmd, (raw ?? {}) as Record<string, unknown>);
    // `wa_upload_bytes`: cabeçalho em JSON e os bytes (como o backend).
    let args = raw as Record<string, unknown>;
    let bytes: Uint8Array | null = null;
    if (raw instanceof Uint8Array) {
      const n = new DataView(raw.buffer, raw.byteOffset).getUint32(0, true);
      args = JSON.parse(new TextDecoder().decode(raw.subarray(4, 4 + n)));
      bytes = raw.subarray(4 + n);
    }
    const id = String(args.id);
    const a = get(id);
    const chat = String(args.chat ?? "");
    if ((a.link.phase === "interrupted" || a.link.phase === "verifying" || a.link.phase === "unavailable") &&
        !["wa_state", "wa_link", "wa_link_cancel", "wa_unlink"].includes(cmd)) throw "Conta inválida.";
    switch (cmd) {
      case "wa_state": {
        const call = new URLSearchParams(location.search).get("chamada");
        if (call !== null && !rang && a.link.phase === "connected") {
          rang = true;
          callTimers.push(setTimeout(() => ring(id, call === "video"), 2000));
          if (call === "duas") callTimers.push(setTimeout(() => ring(id, false, "5511955554444@s.whatsapp.net", "Marcos Lima"), 3000));
        }
        return a.link;
      }
      case "wa_link": {
        clearTimeout(a.timer);
        if (args.verify === true) {
          if (a.link.phase !== "interrupted" || args.phone) throw "Conta inválida.";
          a.link = { phase: "verifying", expired: false, loggedOut: false };
          push(id, a);
          a.timer = setTimeout(() => {
            if (new URLSearchParams(location.search).has("waFalha")) {
              a.link = { phase: "interrupted", expired: false, loggedOut: false, error: "Sem conexão com o WhatsApp." };
            } else {
              Object.assign(a, sample());
              a.link = { phase: "connected", expired: false, loggedOut: false };
              setStatus(id, "ok");
            }
            push(id, a);
          }, 1200);
          return undefined;
        }
        if (a.link.phase !== "unlinked" && a.link.phase !== "linking") throw "Conta inválida.";
        a.link = args.phone
          ? { phase: "linking", code: "ABCD-1234", expired: false, loggedOut: false }
          : { phase: "linking", qr: QR, expired: false, loggedOut: false };
        push(id, a);
        // "Escaneado" depois de 5 s: conecta e traz o histórico.
        a.timer = setTimeout(() => {
          Object.assign(a, sample());
          a.link = { phase: "connected", expired: false, loggedOut: false };
          setStatus(id, "ok");
          push(id, a);
          void emit("papeo://wa-chats", { id });
        }, 5000);
        return undefined;
      }
      case "wa_link_cancel":
        if (a.link.phase !== "linking" && a.link.phase !== "verifying") return undefined;
        clearTimeout(a.timer);
        a.link = { phase: a.link.phase === "verifying" ? "interrupted" : "unlinked", expired: false, loggedOut: false };
        push(id, a);
        return undefined;
      case "wa_unlink":
        clearTimeout(a.timer);
        if (refuseCleanup) {
          refuseCleanup = false;
          a.link = { phase: "unavailable", expired: false, loggedOut: false, error: cleanupError };
          setStatus(id, "noPassword");
          push(id, a);
          throw cleanupError;
        }
        a.link = { phase: "unlinked", expired: false, loggedOut: false };
        a.chats = [];
        a.msgs.clear();
        setStatus(id, "noPassword");
        push(id, a);
        return undefined;
      case "wa_chats": {
        const open = lockedOpen(a);
        return structuredClone(a.chats.filter((c) => open || !c.locked));
      }
      case "wa_messages": {
        guard(a, chat);
        const list = a.msgs.get(chat) ?? [];
        const end = args.before ? list.findIndex((m) => m.id === args.before) : list.length;
        return structuredClone(list.slice(Math.max(0, end - 50), Math.max(0, end)));
      }
      case "wa_older": {
        guard(a, chat);
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        if (new URLSearchParams(location.search).get("celular") === "mudo") return undefined;
        setTimeout(() => {
          const list = a.msgs.get(chat) ?? [];
          const done = olderSent.get(`${id}:${chat}`) ?? 0;
          const n = Math.min(50, Math.max(0, OLDER_ON_PHONE - done));
          const first = list[0]?.ts ?? now();
          const group = chat.endsWith("@g.us");
          // Da mais antiga para a mais nova; número 1 = a mais nova do lote.
          const batch: WaMsg[] = Array.from({ length: n }, (_, k) => {
            const num = done + n - k;
            const photo = num % 10 === 0;
            const mine = num % 3 === 0;
            return {
              id: `OLD-${chat.slice(0, 6)}-${num}`,
              fromMe: mine,
              ...(group && !mine ? { sender: "5511900000002@s.whatsapp.net", senderName: "Pedro" } : {}),
              ts: first - (n - k) * 3600,
              kind: photo ? "image" : "text",
              text: photo ? `Foto antiga ${num}` : `Mensagem antiga nº ${num}`,
              ...(photo ? { hasMedia: true, mime: "image/jpeg", size: 120000, width: 800, height: 600 } : {}),
            } as WaMsg;
          });
          a.msgs.set(chat, [...batch, ...list]);
          olderSent.set(`${id}:${chat}`, done + n);
          void emit("papeo://wa-older", { id, chat, added: n, received: n, noMore: done + n >= OLDER_ON_PHONE });
        }, 1000);
        return undefined;
      }
      case "wa_keep_more": {
        guard(a, chat);
        const c = a.chats.find((x) => x.id === chat);
        if (!c) throw "Conversa não encontrada.";
        c.keepMore = Boolean(args.on) || undefined;
        void emit("papeo://wa-chats", { id });
        return undefined;
      }
      case "wa_open": {
        // Presença do contato aberto (R42): Ana estava online há 10 min.
        if (chat.startsWith("5511987654321")) {
          setTimeout(() => void emit("papeo://wa-presence", { id, chat, online: false, lastSeen: now() - 600 }), 300);
        }
        return undefined;
      }
      case "wa_typing":
      case "wa_active":
        return undefined;
      case "wa_upload_bytes": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        guard(a, chat);
        if (!bytes?.length) throw "Arquivo não encontrado.";
        const name = String(args.name ?? "arquivo");
        const voice = args.voice === true;
        const photo = !voice && /\.(jpe?g|png|webp)$/i.test(name);
        const msg: WaMsg = {
          id: `B${Date.now()}`,
          fromMe: true,
          ts: now(),
          kind: voice ? "voice" : photo ? "image" : "document",
          text: String(args.caption ?? ""),
          fileName: voice || photo ? undefined : name,
          size: bytes.length,
          seconds: voice ? Math.max(1, Math.round(bytes.length / 4000)) : undefined,
          hasMedia: true,
          mime: voice ? "audio/ogg; codecs=opus" : photo ? "image/png" : "application/octet-stream",
          status: "sent",
        };
        a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), msg]);
        const c = a.chats.find((c) => c.id === chat);
        if (c) Object.assign(c, { ts: msg.ts, unread: 0, last: { kind: msg.kind, text: msg.text, fromMe: true, fileName: msg.fileName } });
        void emit("papeo://wa-chats", { id });
        return msg;
      }
      case "wa_poll_vote": {
        guard(a, chat);
        const m = a.msgs.get(chat)?.find((x) => x.id === args.msg);
        if (!m?.poll) throw "Esta enquete não dá para votar daqui.";
        const options = (args.options as string[]).filter((o) => m.poll!.options.includes(o));
        m.poll.votes = (m.poll.votes ?? []).filter((v) => v.voter !== "");
        if (options.length) m.poll.votes.push({ voter: "", options });
        return structuredClone(m);
      }
      case "central_wa_search": {
        const list = a.chats.filter((c) => !c.locked);
        const skip = Number(args.skip);
        const q = String(args.query).trim().toLowerCase();
        const results = list.slice(skip, skip+12).map((c) => [c, q.length < 2 ? [] : (a.msgs.get(c.id) ?? [])
          .filter((m) => !m.revoked && (m.text || m.transcript || m.fileName || "").toLowerCase().includes(q))
          .reverse().slice(0,4).map((m) => ({id:m.id,ts:m.ts,fromMe:m.fromMe,kind:m.kind,text:(m.text || m.transcript || "").slice(0,120)}))]);
        return structuredClone({results,next:skip+12<list.length ? skip+12 : null});
      }
      case "wa_search": {
        guard(a, chat);
        const q = String(args.query).trim().toLowerCase();
        if (!q) return [];
        return (a.msgs.get(chat) ?? [])
          .filter((m) => !m.revoked && `${m.text ?? ""}\n${m.fileName ?? ""}\n${m.transcript ?? ""}`.toLowerCase().includes(q))
          .reverse()
          .slice(0, 50)
          .map((m): WaFound => ({ id: m.id, ts: m.ts, fromMe: m.fromMe, senderName: m.senderName ?? null, kind: m.kind, text: (m.text || m.transcript || "").slice(0, 120) }));
      }
      case "wa_chat_info": {
        guard(a, chat);
        const list = [...(a.msgs.get(chat) ?? [])].reverse().filter((m) => !m.revoked);
        const group = chat.endsWith("@g.us");
        const participants: WaParticipant[] = group ? structuredClone(membersOf(a, chat)) : [];
        const settings = group ? settingsOf(a, chat) : null;
        const c = a.chats.find((x) => x.id === chat);
        return {
          about: group ? (a.about?.get(chat) ?? "Grupo da família — almoços e avisos.") : "Disponível",
          participants,
          group: settings && { ...settings, size: participants.length, ephemeral: c?.ephemeral ?? 0 },
          ephemeral: c?.ephemeral ?? null,
          blocked: group ? null : (a.blocked?.has(chat) ?? false),
          member: group ? !a.left?.has(chat) : null,
          media: list.filter((m) => m.kind === "image" || m.kind === "video"),
          docs: list.filter((m) => m.kind === "document"),
          links: list.flatMap((m) =>
            [...(m.text ?? "").matchAll(/https?:\/\/\S+/g)].map((u): WaFound => ({ id: m.id, ts: m.ts, fromMe: m.fromMe, kind: m.kind, text: u[0] })),
          ),
          partial: a.link.phase !== "connected",
        };
      }
      case "wa_block": {
        guard(a, chat);
        a.blocked ??= new Set();
        if (args.on) a.blocked.add(chat);
        else a.blocked.delete(chat);
        return undefined;
      }
      case "wa_leave_group": {
        guard(a, chat);
        (a.left ??= new Set()).add(chat);
        return undefined;
      }
      case "wa_poll_create": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        guard(a, chat);
        const question = String(args.question).trim();
        const options = (args.options as string[]).map((o) => o.trim()).filter(Boolean);
        if (!question) throw "Escreva a pergunta (até 255 caracteres).";
        if (new Set(options).size !== options.length) throw "As opções não podem se repetir.";
        if (options.length < 2 || options.length > 12) throw "A enquete precisa de 2 a 12 opções.";
        const msg: WaMsg = {
          id: `P${Date.now()}`,
          fromMe: true,
          ts: now(),
          kind: "poll",
          text: question,
          poll: { options, selectable: args.multi ? options.length : 1, votes: [] },
          status: "sent",
        };
        a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), msg]);
        const c = a.chats.find((x) => x.id === chat);
        if (c) Object.assign(c, { ts: msg.ts, last: { kind: "poll", text: question, fromMe: true } });
        void emit("papeo://wa-chats", { id });
        // Alguém vota depois de 1,5 s.
        setTimeout(() => {
          msg.poll!.votes = [...(msg.poll!.votes ?? []), { voter: "5511900000002@s.whatsapp.net", options: [options[0]] }];
          void emit("papeo://wa-message", { id, chat, msg: structuredClone(msg) });
        }, 1500);
        return structuredClone(msg);
      }
      case "wa_profile": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        a.profile ??= { name: "Ygor", about: "Disponível", photo: null };
        return { name: a.profile.name, about: a.profile.about, phone: "+5511999990000", photo: a.profile.photo };
      }
      case "wa_profile_set": {
        a.profile ??= { name: "Ygor", about: "Disponível", photo: null };
        const change = args.change as WaProfileChange;
        if (change.op === "name") {
          const name = change.text.trim();
          if (!name || [...name].length > 25) throw "O nome precisa ter de 1 a 25 caracteres.";
          a.profile.name = name;
        } else if (change.op === "about") {
          if ([...change.text.trim()].length > 139) throw "O recado pode ter até 139 caracteres.";
          a.profile.about = change.text.trim();
        } else a.profile.photo = null;
        return undefined;
      }
      case "wa_photo_bytes": {
        if (!bytes?.length || bytes[0] !== 0xff || bytes[1] !== 0xd8) throw "Use uma foto JPEG de até 1 MB.";
        if (bytes.length > 1024 * 1024) throw "Use uma foto JPEG de até 1 MB.";
        let url = "data:image/jpeg;base64,";
        let bin = "";
        for (const b of bytes) bin += String.fromCharCode(b);
        url += btoa(bin);
        if (args.chat) {
          guard(a, chat);
          if (!canEdit(a, chat)) throw SEM_PERMISSAO;
          (a.photos ??= new Map()).set(chat, url);
        } else {
          a.profile ??= { name: "Ygor", about: "Disponível", photo: null };
          a.profile.photo = url;
        }
        return undefined;
      }
      case "wa_chat_set": {
        guard(a, chat);
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        const change = args.change as WaChatChange;
        const c = a.chats.find((x) => x.id === chat);
        const group = chat.endsWith("@g.us");
        if (change.op === "ephemeral") {
          if (![0, 86400, 604800, 7776000].includes(change.seconds)) throw "Prazo inválido.";
          if (group && !canEdit(a, chat)) throw SEM_PERMISSAO;
          if (c) c.ephemeral = change.seconds || null;
          void emit("papeo://wa-chats", { id });
          return undefined;
        }
        if (!group) throw "Conversa não encontrada.";
        const s = settingsOf(a, chat);
        if (change.op === "subject") {
          const name = change.text.trim();
          if (!name || [...name].length > 100) throw "O nome do grupo precisa ter de 1 a 100 caracteres.";
          if (!canEdit(a, chat)) throw SEM_PERMISSAO;
          if (c) c.name = name;
          void emit("papeo://wa-chats", { id });
        } else if (change.op === "description") {
          if (!canEdit(a, chat)) throw SEM_PERMISSAO;
          (a.about ??= new Map()).set(chat, change.text.trim());
        } else if (change.op === "removePhoto") {
          if (!canEdit(a, chat)) throw SEM_PERMISSAO;
          a.photos?.delete(chat);
        } else {
          if (!s.admin) throw SEM_PERMISSAO;
          s[change.op] = change.on;
        }
        return undefined;
      }
      case "wa_group_create": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        const name = String(args.name).trim();
        if (!name || [...name].length > 100) throw "O nome do grupo precisa ter de 1 a 100 caracteres.";
        const members = (args.members as string[]).map(asJid);
        if (!members.length || members.length > 256) throw "Escolha de 1 a 256 participantes.";
        if (members.some((m) => !m)) throw "Participante inválido.";
        const jid = `1203630000${Date.now()}@g.us`;
        // Números terminados em 0000 não deixam ser adicionados (privacidade).
        const failed: WaMemberFailure[] = members.filter((m) => m!.startsWith("55") && m!.split("@")[0].endsWith("0000")).map((m) => ({ jid: m!, name: null, phone: `+${m!.split("@")[0]}`, code: "403" }));
        const inside = members.filter((m) => !failed.some((f) => f.jid === m));
        a.chats.unshift({ id: jid, name, phone: null, group: true, ts: now(), unread: 0, muted: false, last: null, archived: false, locked: false, markedUnread: false });
        a.msgs.set(jid, []);
        (a.members ??= new Map()).set(jid, [
          { jid: "5511999990000@s.whatsapp.net", phone: "+5511999990000", name: null, admin: true, owner: true, me: true },
          ...inside.map((m) => ({ jid: m!, phone: `+${m!.split("@")[0]}`, name: nameOf(a, m!), admin: false })),
        ]);
        (a.settings ??= new Map()).set(jid, { announce: false, locked: false, approval: false, admin: true, size: 0, ephemeral: 0 });
        void emit("papeo://wa-chats", { id });
        return { chat: jid, failed };
      }
      case "wa_group_members": {
        guard(a, chat);
        if (!chat.endsWith("@g.us")) throw "Conversa não encontrada.";
        const s = settingsOf(a, chat);
        if (!s.admin) throw SEM_PERMISSAO;
        const action = args.action as WaMemberAction;
        const members = (args.members as string[]).map(asJid);
        if (!members.length || members.some((m) => !m)) throw "Participante inválido.";
        const list = membersOf(a, chat);
        const failed: WaMemberFailure[] = [];
        for (const m of members as string[]) {
          const p = list.find((x) => x.jid === m);
          if (action === "add" || action === "approve") {
            if (p) failed.push({ jid: m, name: p.name, phone: p.phone, code: "409" });
            else if (m.split("@")[0].endsWith("0000")) failed.push({ jid: m, name: null, phone: `+${m.split("@")[0]}`, code: "403" });
            else list.push({ jid: m, phone: `+${m.split("@")[0]}`, name: nameOf(a, m), admin: false });
            if (action === "approve") a.requests?.set(chat, (a.requests.get(chat) ?? []).filter((r) => r.jid !== m));
          } else if (action === "reject") {
            a.requests?.set(chat, (a.requests.get(chat) ?? []).filter((r) => r.jid !== m));
          } else if (!p || p.owner) {
            failed.push({ jid: m, name: p?.name ?? null, phone: p?.phone ?? null, code: "406" });
          } else if (action === "remove") list.splice(list.indexOf(p), 1);
          else p.admin = action === "promote";
        }
        setTimeout(() => void emit("papeo://wa-group", { id, chat }), 300);
        return failed;
      }
      case "wa_group_invite": {
        guard(a, chat);
        if (!settingsOf(a, chat).admin) throw SEM_PERMISSAO;
        a.invite ??= new Map();
        if (args.reset || !a.invite.has(chat)) a.invite.set(chat, `https://chat.whatsapp.com/${Math.random().toString(36).slice(2, 12)}Ab3`);
        return a.invite.get(chat);
      }
      case "wa_group_requests": {
        guard(a, chat);
        if (!settingsOf(a, chat).admin) throw SEM_PERMISSAO;
        a.requests ??= new Map();
        if (!a.requests.has(chat)) {
          a.requests.set(chat, [{ jid: "5511977776666@s.whatsapp.net", name: null, phone: "+5511977776666", at: now() - 3600 }]);
        }
        return structuredClone(a.requests.get(chat));
      }
      case "wa_group_join": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        const code = String(args.link).trim().replace(/^https?:\/\//, "").replace(/^chat\.whatsapp\.com\//, "").replace(/^invite\//, "").split(/[?#]/)[0].replace(/\/$/, "");
        if (!/^[A-Za-z0-9]{6,64}$/.test(code)) throw "Link de convite inválido.";
        const approval = code.toLowerCase().startsWith("aprov");
        if (!args.confirm) {
          return { preview: { name: approval ? "Clube do livro" : "Corrida de domingo", description: "Encontros às 7h no parque.", size: 18, approval }, chat: null, pending: false };
        }
        if (approval) return { preview: null, chat: null, pending: true };
        const jid = `1203631111${code.length}@g.us`;
        if (!a.chats.some((c) => c.id === jid)) {
          a.chats.unshift({ id: jid, name: "Corrida de domingo", phone: null, group: true, ts: now(), unread: 0, muted: false, last: null, archived: false, locked: false, markedUnread: false });
          a.msgs.set(jid, []);
        }
        void emit("papeo://wa-chats", { id });
        return { preview: null, chat: jid, pending: false };
      }
      case "wa_read": {
        const c = a.chats.find((c) => c.id === chat);
        if (c) Object.assign(c, { unread: 0, markedUnread: false });
        void emit("papeo://wa-chats", { id });
        return undefined;
      }
      case "wa_send": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        const quoted = args.quote ? a.msgs.get(chat)?.find((m) => m.id === args.quote) : undefined;
        const msg: WaMsg = {
          id: `S${Date.now()}`,
          fromMe: true,
          ts: now(),
          kind: "text",
          text: String(args.text).trim(),
          quote: quoted ? { id: quoted.id, sender: quoted.sender, text: quoted.text ?? "", kind: quoted.kind } : null,
          mentions: ((args.mentions as string[] | undefined) ?? []).map((jid) => ({
            jid,
            name: jid.startsWith("5511900000001") ? "Mãe" : jid.startsWith("5511900000002") ? "Pedro" : null,
          })),
          status: "sent",
        };
        a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), msg]);
        // Recibos (R41) e "digitando" (R42) do outro lado.
        setTimeout(() => {
          msg.status = "delivered";
          void emit("papeo://wa-message", { id, chat, msg: structuredClone(msg) });
          void emit("papeo://wa-presence", { id, chat, typing: "typing", sender: chat, senderName: null });
        }, 1000);
        setTimeout(() => {
          msg.status = "read";
          void emit("papeo://wa-message", { id, chat, msg: structuredClone(msg) });
        }, 2000);
        const c = a.chats.find((c) => c.id === chat);
        const shown = (msg.mentions ?? []).reduce((s, m) => s.split(`@${m.jid.split("@")[0]}`).join(`@${m.name ?? m.jid.split("@")[0]}`), msg.text ?? "");
        if (c) Object.assign(c, { ts: msg.ts, unread: 0, last: { kind: "text", text: shown, fromMe: true } });
        void emit("papeo://wa-chats", { id });
        // Resposta de exemplo depois de 3 s.
        setTimeout(() => {
          void emit("papeo://wa-presence", { id, chat, typing: "idle", sender: chat });
          const reply: WaMsg = { id: `R${Date.now()}`, fromMe: false, ts: now(), kind: "text", text: "👍 Recebido!" };
          a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), reply]);
          if (c) Object.assign(c, { ts: reply.ts, last: { kind: "text", text: reply.text, fromMe: false } });
          void emit("papeo://wa-message", { id, chat, msg: reply });
          void emit("papeo://wa-chats", { id });
        }, 3000);
        return msg;
      }
      case "wa_media": {
        const m = a.msgs.get(chat)?.find((x) => x.id === args.msg);
        if (!m?.hasMedia) throw "Esta mensagem não tem arquivo para baixar.";
        // Visualizador de fotos (spec 54): `?foto=lenta` demora, `?foto=falha` falha.
        const foto = new URLSearchParams(location.search).get("foto");
        if (args.mode === "binary") {
          if (m.kind === "image" && foto === "falha") throw "Não foi possível baixar o arquivo.";
          const data = m.kind === "voice" || m.kind === "audio" ? silentWav() : photoSvg(m.id);
          // O mock gera SVG e WAV locais. Uma string só é aceita em dev.
          return foto === "lenta" ? new Promise((r) => setTimeout(() => r(data), 2500)) : data;
        }
        if (args.mode === "data" && m.kind === "image" && foto === "falha") return Promise.reject("Não foi possível baixar o arquivo.");
        if (args.mode === "data" && m.kind === "image" && foto === "lenta") return new Promise((r) => setTimeout(() => r(photoSvg(m.id)), 2500));
        if (args.mode === "data") return m.kind === "voice" || m.kind === "audio" ? silentWav() : photoSvg(m.id);
        // "Abriu" na visualização (só imagem e PDF); o resto vai a Downloads.
        if (args.mode === "view" && (m.kind === "image" || m.mime === "application/pdf")) return "";
        return "C:\\Users\\Ana\\Downloads\\" + (m.fileName ?? "WhatsApp 2026-12-08 10.00.00.ogg");
      }
      case "wa_upload": {
        if (a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        const name = String(args.path).split(/[\\/]/).pop() ?? "arquivo";
        const photo = /\.(jpe?g|png|webp)$/i.test(name);
        const msg: WaMsg = {
          id: `U${Date.now()}`,
          fromMe: true,
          ts: now(),
          kind: photo ? "image" : "document",
          text: String(args.caption ?? ""),
          fileName: photo ? undefined : name,
          size: 48000,
          hasMedia: true,
          mime: photo ? "image/jpeg" : "application/pdf",
        };
        a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), msg]);
        const c = a.chats.find((c) => c.id === chat);
        if (c) Object.assign(c, { ts: msg.ts, unread: 0, last: { kind: msg.kind, text: msg.text, fromMe: true, fileName: msg.fileName } });
        void emit("papeo://wa-chats", { id });
        return msg;
      }
      case "wa_react": {
        const m = a.msgs.get(chat)?.find((x) => x.id === args.msg);
        if (!m) throw "Mensagem não encontrada.";
        m.reactions = (m.reactions ?? []).filter((r) => r.sender !== "");
        if (args.emoji) m.reactions.push({ sender: "", emoji: String(args.emoji) });
        return structuredClone(m);
      }
      case "wa_chat_action": {
        const c = a.chats.find((x) => x.id === chat);
        if (!c) throw "Conversa não encontrada.";
        guard(a, chat);
        const act = args.action as WaChatAction;
        if (act.op !== "remind" && a.link.phase !== "connected") throw "Sem conexão com o WhatsApp. Tente de novo em instantes.";
        switch (act.op) {
          case "archive":
            c.archived = act.on;
            if (act.on) c.pinned = null;
            break;
          case "pin":
            if (act.on && !c.pinned && a.chats.filter((x) => x.pinned).length >= 3) throw "Dá para fixar até 3 conversas.";
            c.pinned = act.on ? now() : null;
            break;
          case "lock":
            if (act.on && lock().method === "none") throw NO_METHOD;
            c.locked = act.on;
            if (a.labels?.some((l) => l.chat === chat)) labelsChanged(id);
            break;
          case "read":
            Object.assign(c, act.read ? { unread: 0, markedUnread: false } : { markedUnread: true });
            break;
          case "mute":
            c.muted = true;
            break;
          case "unmute":
            c.muted = false;
            break;
          case "delete":
            a.chats = a.chats.filter((x) => x.id !== chat);
            a.msgs.delete(chat);
            dropLabels(id, a, (l) => l.chat !== chat);
            break;
          case "clear":
            a.msgs.set(chat, (a.msgs.get(chat) ?? []).filter((m) => m.starred));
            Object.assign(c, { last: lastOf(a, chat), unread: 0, markedUnread: false });
            break;
          case "remind":
            if (act.at !== null && act.at <= now()) throw "Escolha um horário no futuro.";
            c.remindAt = act.at;
            break;
        }
        void emit("papeo://wa-chats", { id });
        return undefined;
      }
      case "wa_msg_action": {
        guard(a, chat);
        const list = a.msgs.get(chat) ?? [];
        const m = list.find((x) => x.id === args.msg);
        if (!m) throw "Mensagem não encontrada.";
        const act = args.action as WaMsgAction;
        const age = now() - m.ts;
        switch (act.op) {
          case "edit":
            if (!m.fromMe || m.revoked || m.kind !== "text") throw "Só dá para editar mensagens de texto suas.";
            if (age > 15 * 60) throw "Só dá para editar até 15 minutos depois do envio.";
            Object.assign(m, { text: act.text.trim(), edited: true });
            break;
          case "revoke":
            if (!m.fromMe || m.revoked) throw "Só dá para apagar para todos as suas mensagens.";
            if (age > 2 * 86400) throw "Só dá para apagar para todos até 2 dias depois do envio.";
            Object.assign(m, { revoked: true, text: "", thumb: undefined, hasMedia: false, quote: null, fileName: undefined });
            break;
          case "star":
            m.starred = act.on;
            break;
          case "delete":
            a.msgs.set(chat, list.filter((x) => x !== m));
            dropLabels(id, a, (l) => !(l.chat === chat && l.msg.id === m.id));
            break;
        }
        if (act.op === "edit" || act.op === "revoke") syncLabel(id, a, chat, m);
        const c = a.chats.find((x) => x.id === chat);
        if (c) c.last = lastOf(a, chat);
        void emit("papeo://wa-chats", { id });
        return act.op === "delete" ? null : structuredClone(m);
      }
      case "wa_labels": {
        const open = lockedOpen(a);
        return (a.labels ?? [])
          .map((l) => labelView(a, l))
          .filter((l) => open || !l.locked)
          .sort((x, y) => y.at - x.at);
      }
      case "wa_label_set": {
        guard(a, chat);
        a.labels ??= [];
        const name = [...String(args.name).replace(/\s+/g, " ").trim()].slice(0, 40).join("");
        if (!name) throw "Dê um nome à etiqueta.";
        const note = [...String(args.note ?? "").trim()].slice(0, 500).join("");
        const live = a.msgs.get(chat)?.find((x) => x.id === args.msg && !x.call);
        let l = a.labels.find((x) => x.chat === chat && x.msg.id === args.msg);
        // `?etiquetas=sem-audio`: a cópia do áudio não é feita (R5).
        const copies = new URLSearchParams(location.search).get("etiquetas") !== "sem-audio";
        if (l) {
          Object.assign(l, { name, note: note || undefined });
          if (live) l.msg = labelCopy(live);
        } else {
          if (!live) throw "Mensagem não encontrada.";
          if (live.viewOnce || live.revoked) throw "Esta mensagem não pode receber etiqueta.";
          if (a.labels.length >= 500) throw "Limite de 500 etiquetas nesta conta. Tire alguma para pôr outra.";
          const key = Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join("");
          l = { key, chat, name, note: note || undefined, at: now(), msg: labelCopy(live) };
          a.labels.push(l);
        }
        const stored = l;
        const audioKind = stored.msg.kind === "voice" || stored.msg.kind === "audio";
        if (audioKind && !stored.audio && live?.hasMedia && copies && a.link.phase === "connected") {
          // Como no app: a cópia do áudio chega um instante depois.
          setTimeout(() => {
            if (!a.labels?.includes(stored)) return;
            stored.audio = true;
            labelsChanged(id);
          }, 400);
        }
        labelsChanged(id);
        return labelView(a, stored);
      }
      case "wa_label_remove": {
        guard(a, chat);
        dropLabels(id, a, (l) => !(l.chat === chat && l.msg.id === args.msg));
        return undefined;
      }
      case "wa_label_stored": {
        guard(a, chat);
        return !!a.msgs.get(chat)?.some((x) => x.id === args.msg && !x.call);
      }
      case "wa_label_audio": {
        guard(a, chat);
        const l = a.labels?.find((x) => x.chat === chat && x.msg.id === args.msg);
        if (!l?.audio || l.msg.revoked) throw "Esta etiqueta não guardou o áudio.";
        return silentWav();
      }
      case "wa_transcribe": {
        guard(a, chat);
        const live = a.msgs.get(chat)?.find((x) => x.id === args.msg && !x.call);
        const l = a.labels?.find((x) => x.chat === chat && x.msg.id === args.msg);
        const m = live ?? l?.msg;
        if (!m) throw "Mensagem não encontrada.";
        if (m.revoked || (m.kind !== "voice" && m.kind !== "audio") || !(live?.hasMedia || l?.audio)) throw "Esta mensagem não tem áudio para transcrever.";
        if (!speech.installed) throw "Baixe um modelo em Configurações → Transcrição de áudio para transcrever.";
        if (speech.busy) throw "Já há uma transcrição em andamento. Espere ela terminar.";
        speech.busy = true;
        speechChanged();
        // Um trecho a cada 28 s de áudio, como o motor.
        const total = Math.max(1, Math.ceil((m.seconds ?? 10) / 28));
        const msgId = String(args.msg);
        return new Promise<string>((resolve, reject) => {
          let done = 0;
          const step = () => void emit("papeo://wa-transcribe", { id, chat, msg: msgId, done, total });
          const end = () => {
            hearCancel = null;
            speech.busy = false;
            speechChanged();
            void emit("papeo://wa-transcribe", { id, end: true });
          };
          step();
          const timer = setInterval(() => {
            done += 1;
            step();
            if (done < total) return;
            clearInterval(timer);
            end();
            const text = HEARD[msgId] ?? "Bom dia! Segue o que combinamos por telefone, me avisa se ficou alguma dúvida.";
            if (live) {
              live.transcript = text;
              void emit("papeo://wa-message", { id, chat, msg: structuredClone(live) });
              syncLabel(id, a, chat, live);
            } else if (l) {
              l.msg.transcript = text;
              labelsChanged(id);
            }
            resolve(text);
          }, 900);
          hearCancel = () => {
            clearInterval(timer);
            end();
            reject("Transcrição cancelada.");
          };
        });
      }
      case "wa_forward": {
        guard(a, chat);
        const m = a.msgs.get(chat)?.find((x) => x.id === args.msg);
        if (!m || m.revoked) throw "Mensagem não encontrada.";
        const to = args.to as string[];
        if (!to.length || to.length > 5) throw "Escolha de 1 a 5 conversas.";
        for (const target of to) {
          const copy: WaMsg = { ...structuredClone(m), id: `W${Date.now()}${target.slice(0, 4)}`, fromMe: true, ts: now(), sender: undefined, senderName: undefined, forwarded: true, reactions: [], starred: false, edited: false, quote: null };
          a.msgs.set(target, [...(a.msgs.get(target) ?? []), copy]);
          const c = a.chats.find((x) => x.id === target);
          if (c) Object.assign(c, { ts: copy.ts, last: lastOf(a, target), unread: 0 });
        }
        void emit("papeo://wa-chats", { id });
        return to.length;
      }
      case "wa_new_chat": {
        const digits = String(args.phone).replace(/\D/g, "");
        if (digits.length < 8 || digits.length > 15) throw "Número inválido: use o código do país e o DDD (ex.: +55 11 98765-4321).";
        // Na demonstração, números terminados em 0000 não têm WhatsApp.
        if (digits.endsWith("0000")) throw "Este número não tem WhatsApp.";
        const jid = `${digits}@s.whatsapp.net`;
        if (!a.chats.some((c) => c.id === jid)) {
          a.chats.unshift({ id: jid, name: null, phone: `+${digits}`, group: false, ts: now(), unread: 0, muted: false, last: null, archived: false, locked: false, markedUnread: false });
          a.msgs.set(jid, []);
        }
        void emit("papeo://wa-chats", { id });
        return jid;
      }
      case "wa_locked": {
        const locked = a.chats.filter((c) => c.locked);
        return {
          count: locked.length,
          unread: locked.reduce((n, c) => n + Math.max(c.unread, c.markedUnread ? 1 : 0), 0),
          open: lockedOpen(a),
          openSecs: lockedOpen(a) ? Math.ceil(((a.lockedOpen ?? 0) - Date.now()) / 1000) : null,
          method: lock().method,
        };
      }
      case "wa_locked_open": {
        if (args.open) {
          const l = lock();
          if (l.method === "none") throw NO_METHOD;
          if (l.method === "pin" && args.pin !== l.pin) throw "PIN incorreto.";
          a.lockedOpen = Date.now() + 10 * 60 * 1000;
        } else {
          a.lockedOpen = 0;
        }
        void emit("papeo://wa-chats", { id });
        return undefined;
      }
      // ---- Etapa 7 (R60–R66)
      case "wa_statuses": {
        const s = storiesOf(a);
        // Contato com conversa trancada só com "Trancadas" aberta (R60).
        const hidden = (jid: string) => a.chats.some((c) => c.id === jid && c.locked) && !lockedOpen(a);
        return { authors: s.authors.filter((x) => !hidden(x.jid)), mine: s.mine };
      }
      case "wa_status_seen": {
        const au = storiesOf(a).authors.find((x) => x.jid === args.author);
        const it = au?.items.find((x) => x.id === args.status);
        if (au && it && !it.seen) {
          it.seen = true;
          au.unseen = au.items.filter((x) => !x.seen).length;
          void emit("papeo://wa-status", { id });
        }
        return undefined;
      }
      case "wa_status_media":
        return photoSvg(String(args.status));
      case "wa_status_audience":
        return { mode: "contacts", count: 87, problem: null };
      case "wa_status_post": {
        const post = args.post as WaStatusPost;
        if (post.kind === "text" && !post.text.trim()) throw "Escreva o status.";
        if (post.kind !== "text" && !bytes?.length) throw "Escolha a foto ou o vídeo.";
        const t = Math.floor(Date.now() / 1000);
        const item: WaStatusItem = {
          id: `st-me-${t}`,
          fromMe: true,
          ts: t,
          kind: post.kind,
          text: post.kind === "text" ? post.text : (post.caption ?? undefined),
          background: post.kind === "text" ? post.background : null,
          hasMedia: post.kind !== "text",
          thumb: post.kind === "text" ? undefined : THUMB,
          seconds: post.kind === "video" ? post.seconds : undefined,
          seen: true,
          deletable: true,
          viewers: [],
        };
        storiesOf(a).mine.push(item);
        void emit("papeo://wa-status", { id });
        return item;
      }
      case "wa_status_delete": {
        const s = storiesOf(a);
        const it = s.mine.find((x) => x.id === args.status);
        if (!it) throw "Status não encontrado.";
        if (!it.deletable) throw "Este status foi publicado pelo celular: apague por lá.";
        s.mine = s.mine.filter((x) => x.id !== args.status);
        void emit("papeo://wa-status", { id });
        return undefined;
      }
      case "wa_channels":
        return channelsOf(a);
      case "wa_channel_messages": {
        if (!channelsOf(a).some((c) => c.jid === args.channel)) throw "Canal não encontrado.";
        const list = postsOf(a, String(args.channel));
        const before = typeof args.before === "number" ? args.before : null;
        const older = before === null ? list : list.filter((p) => p.serverId < before);
        return older.slice(-30);
      }
      case "wa_channel_watch":
        return undefined;
      case "wa_channel_act": {
        const action = args.action as WaChannelAction;
        const channel = String(args.channel);
        const list = channelsOf(a);
        switch (action.op) {
          case "follow": {
            if (!list.some((c) => c.jid === channel)) {
              list.push({ jid: channel, name: "Canal do link", description: "Prévia do mock.", subscribers: 99, verified: false, muted: false, role: "subscriber" });
            }
            return undefined;
          }
          case "unfollow":
            a.channels = list.filter((c) => c.jid !== channel);
            return undefined;
          case "mute": {
            const c = list.find((x) => x.jid === channel);
            if (c) c.muted = action.on;
            return undefined;
          }
          case "react": {
            const p = postsOf(a, channel).find((x) => x.serverId === action.serverId);
            if (!p) throw "Publicação não encontrada.";
            const counts = new Map(p.counts.map((c) => [c.emoji, c.count]));
            if (p.myReaction) counts.set(p.myReaction, Math.max(0, (counts.get(p.myReaction) ?? 1) - 1));
            if (action.emoji) counts.set(action.emoji, (counts.get(action.emoji) ?? 0) + 1);
            p.myReaction = action.emoji || null;
            p.counts = [...counts].filter(([, n]) => n > 0).map(([emoji, count]) => ({ emoji, count })).sort((x, y) => y.count - x.count);
            void emit("papeo://wa-channel", { id, channel, kind: "counts", serverId: p.serverId, counts: p.counts, pollCounts: p.pollCounts ?? null });
            return undefined;
          }
          case "vote": {
            const p = postsOf(a, channel).find((x) => x.serverId === action.serverId);
            if (!p?.poll) throw "Enquete não encontrada.";
            const mine = p.poll.votes?.find((v) => v.voter === "")?.options ?? [];
            const counts = [...(p.pollCounts ?? p.poll.options.map(() => 0))];
            p.poll.options.forEach((o, i) => {
              if (mine.includes(o)) counts[i] = Math.max(0, counts[i] - 1);
              if (action.options.includes(o)) counts[i] += 1;
            });
            p.pollCounts = counts;
            p.poll.votes = action.options.length ? [{ voter: "", options: action.options }] : [];
            void emit("papeo://wa-channel", { id, channel, kind: "counts", serverId: p.serverId, counts: p.counts, pollCounts: counts });
            return undefined;
          }
        }
        return undefined;
      }
      case "wa_channel_preview": {
        const m = /^(?:https?:\/\/)?(?:www\.)?whatsapp\.com\/channel\/([A-Za-z0-9]{6,64})\/?$/.exec(String(args.link).trim());
        if (!m) throw "Link de canal inválido.";
        // Link que começa com "papeo": o canal que já sigo.
        const known = m[1].startsWith("papeo") ? channelsOf(a)[0] : undefined;
        if (known) return { ...known, following: true };
        return { jid: `120363999999999${m[1].length.toString().padStart(3, "0")}@newsletter`, name: "Canal do link", description: "Prévia do mock.", subscribers: 99, verified: false, muted: false, role: null, following: false };
      }
      case "wa_channel_media":
        return photoSvg(String(args.serverId));
      case "wa_channel_picture":
        return args.channel === NEWS ? avatarSvg("P", "#1e6e4f") : null;
      case "wa_communities": {
        const groups = communityOf(a).get(BAIRRO) ?? [];
        const list: WaCommunity[] = [{ jid: BAIRRO, name: "Bairro Jardins", joined: groups.filter((g) => g.member).length }];
        return list;
      }
      case "wa_community_groups": {
        const groups = communityOf(a).get(String(args.community));
        if (!groups) throw "Comunidade não encontrada.";
        // Grupo trancado só com "Trancadas" aberta (R66).
        return groups.filter((g) => !(a.chats.some((c) => c.id === g.jid && c.locked) && !lockedOpen(a)));
      }
      case "wa_community_join": {
        const groups = communityOf(a).get(String(args.community));
        const g = groups?.find((x) => x.jid === args.group);
        if (!g) throw "Grupo não encontrado.";
        // "Segurança" pede aprovação.
        if (g.name === "Segurança") return null;
        g.member = true;
        if (!a.chats.some((c) => c.id === g.jid)) {
          a.chats.unshift({ id: g.jid, name: g.name, phone: null, group: true, ts: Math.floor(Date.now() / 1000), unread: 0, muted: false, last: null, archived: false, locked: false, markedUnread: false });
          a.msgs.set(g.jid, []);
          void emit("papeo://wa-chats", { id });
        }
        return g.jid;
      }
      case "wa_avatar":
        return chat.startsWith("5511987654321") ? avatarSvg("A", "#c2410c") : chat.endsWith("@g.us") ? avatarSvg("F", "#0f766e") : null;
      default:
        throw `wa mock: comando desconhecido ${cmd}`;
    }
  };
}
