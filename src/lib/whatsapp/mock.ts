// WhatsApp no leitor do Papeo (spec 52) para `pnpm dev` no navegador:
// conversas de exemplo, vinculação simulada (QR que "é escaneado" em
// alguns segundos) e eventos como os do backend. Nunca entra no app.
import { emit } from "@tauri-apps/api/event";
import type { WaChat, WaLink, WaMsg } from "../api";

const QR_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/>' +
  '<path d="M4,4h7v7h-7zM5,5v5h5v-5zM6,6h3v3h-3zM18,4h7v7h-7zM19,5v5h5v-5zM20,6h3v3h-3zM4,18h7v7h-7zM5,19v5h5v-5zM6,20h3v3h-3zM13,4h1v1h-1zM14,6h2v1h-2zM12,9h1v2h-1zM13,13h3v1h-3zM16,15h2v2h-2zM19,13h1v3h-1zM21,17h3v1h-3zM13,19h2v2h-2zM17,20h1v4h-1zM20,21h4v1h-4zM14,23h2v1h-2z" fill="#000"/></svg>';
const QR = `data:image/svg+xml;base64,${btoa(QR_SVG)}`;

// Miniatura JPEG 1×1 cinza (base64).
const THUMB =
  "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AKp//2Q==";

type Account = { link: WaLink; chats: WaChat[]; msgs: Map<string, WaMsg[]>; timer?: ReturnType<typeof setTimeout> };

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

function sample(): { chats: WaChat[]; msgs: Map<string, WaMsg[]> } {
  const t = now();
  const ana = "5511987654321@s.whatsapp.net";
  const fam = "120363000000000001@g.us";
  const leo = "5521912345678@s.whatsapp.net";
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
    { id: "A2", fromMe: true, ts: t - 3500, kind: "text", text: "Vi sim, mando as fotos já", reactions: [{ sender: ana, emoji: "👍" }] },
    { id: "A3", fromMe: true, ts: t - 3400, kind: "image", text: "Sala pronta", thumb: THUMB, hasMedia: true, mime: "image/jpeg", size: 284000, width: 1280, height: 960 },
    { id: "A4", fromMe: false, ts: t - 600, kind: "text", text: "Ficou ótimo! https://exemplo.com.br/orcamento", quote: { id: "A3", text: "Sala pronta", kind: "image" } },
    { id: "A5", fromMe: false, ts: t - 300, kind: "voice", seconds: 14, hasMedia: true, mime: "audio/ogg" },
    { id: "A6", fromMe: false, ts: t - 120, kind: "document", fileName: "orcamento-final.pdf", size: 120000, hasMedia: true, mime: "application/pdf" },
  ]);
  msgs.set(fam, [
    { id: "G1", fromMe: false, sender: "5511900000001@s.whatsapp.net", senderName: "Mãe", ts: t - 7200, kind: "text", text: "Almoço no domingo?" },
    { id: "G2", fromMe: false, sender: "5511900000002@s.whatsapp.net", senderName: "Pedro", ts: t - 7100, kind: "text", text: "Eu vou!", edited: true },
    { id: "G3", fromMe: false, sender: "5511900000002@s.whatsapp.net", senderName: "Pedro", ts: t - 7000, kind: "text", revoked: true },
    { id: "G4", fromMe: true, ts: t - 6900, kind: "text", text: "Levo a sobremesa 🍰" },
    // Foto sem miniatura embutida (R39): aparece pela imagem baixada.
    { id: "G5", fromMe: false, sender: "5511900000002@s.whatsapp.net", senderName: "Pedro", ts: t - 6800, kind: "image", hasMedia: true, mime: "image/jpeg", size: 1200000, width: 900, height: 1200 },
  ]);
  msgs.set(leo, [{ id: "L1", fromMe: false, ts: t - 86400 * 3, kind: "sticker", hasMedia: true }]);
  const last = (chat: string): WaChat["last"] => {
    const m = msgs.get(chat)!.at(-1)!;
    return { kind: m.kind, text: m.text ?? "", fromMe: m.fromMe, senderName: m.senderName, fileName: m.fileName, revoked: m.revoked };
  };
  return {
    msgs,
    chats: [
      { id: ana, name: "Ana Souza", phone: "+5511987654321", group: false, ts: t - 120, unread: 3, muted: false, last: last(ana) },
      { id: fam, name: "Família", phone: null, group: true, ts: t - 6900, unread: 0, muted: true, last: last(fam) },
      { id: leo, name: null, phone: "+5521912345678", group: false, ts: t - 86400 * 3, unread: 0, muted: false, last: last(leo) },
    ],
  };
}

/** Comandos `wa_*` do mock. `setStatus` muda o `mailStatus` da conta. */
export function createWaMock(setStatus: (id: string, state: string) => void) {
  const accounts = new Map<string, Account>();
  const get = (id: string): Account => {
    let a = accounts.get(id);
    if (!a) {
      // Contas da demonstração já vêm vinculadas; as novas, não.
      const linked = id === "svc-h";
      a = { link: { phase: linked ? "connected" : "unlinked", expired: false, loggedOut: false }, chats: [], msgs: new Map() };
      if (linked) Object.assign(a, sample());
      accounts.set(id, a);
    }
    return a;
  };
  const push = (id: string, a: Account) => void emit("papeo://wa-state", { id, link: a.link });

  return (cmd: string, args: Record<string, unknown>): unknown => {
    const id = String(args.id);
    const a = get(id);
    const chat = String(args.chat ?? "");
    switch (cmd) {
      case "wa_state":
        return a.link;
      case "wa_link": {
        clearTimeout(a.timer);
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
        clearTimeout(a.timer);
        a.link = { phase: "unlinked", expired: false, loggedOut: false };
        push(id, a);
        return undefined;
      case "wa_unlink":
        clearTimeout(a.timer);
        a.link = { phase: "unlinked", expired: false, loggedOut: false };
        a.chats = [];
        a.msgs.clear();
        setStatus(id, "noPassword");
        push(id, a);
        return undefined;
      case "wa_chats":
        return structuredClone(a.chats);
      case "wa_messages": {
        const list = a.msgs.get(chat) ?? [];
        const end = args.before ? list.findIndex((m) => m.id === args.before) : list.length;
        return structuredClone(list.slice(Math.max(0, end - 50), Math.max(0, end)));
      }
      case "wa_open":
        return undefined;
      case "wa_read": {
        const c = a.chats.find((c) => c.id === chat);
        if (c) c.unread = 0;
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
        };
        a.msgs.set(chat, [...(a.msgs.get(chat) ?? []), msg]);
        const c = a.chats.find((c) => c.id === chat);
        if (c) Object.assign(c, { ts: msg.ts, unread: 0, last: { kind: "text", text: msg.text, fromMe: true } });
        void emit("papeo://wa-chats", { id });
        // Resposta de exemplo depois de 3 s.
        setTimeout(() => {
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
      case "wa_avatar":
        return chat.startsWith("5511987654321") ? avatarSvg("A", "#c2410c") : chat.endsWith("@g.us") ? avatarSvg("F", "#0f766e") : null;
      default:
        throw `wa mock: comando desconhecido ${cmd}`;
    }
  };
}
