// Envios de e-mail em espera para desfazer (spec 16). Estado global: vive
// mesmo com o leitor da conta desmontado (troca de conta durante a espera).
// O backend guarda o e-mail no disco até ele voltar ao editor
// (`mailUnsentTaken`), então um e-mail devolvido não se perde se o app
// fechar antes de a conta abrir.
import { t } from "./i18n.svelte";
import { api, onMailOutbox, onMailSend, type MailDraft } from "./api";

export interface Pending {
  holdId: string;
  /** Conta. */
  id: string;
  subject: string;
  /** Fim da espera (ms, relógio local). */
  until: number;
}

/** E-mail que volta ao editor: desfeito, falhou ou sobrou de outra sessão. */
export interface Returned {
  holdId: string;
  id: string;
  draft: MailDraft;
  notice: string;
  error: boolean;
}

export const outbox = $state({
  pending: [] as Pending[],
  returned: [] as Returned[],
  /** Último envio concluído (para o aviso "enviado"), por conta. */
  sent: null as { id: string; n: number } | null,
});

let started: Promise<unknown> | null = null;
let sentCount = 0;
/** Envios que já terminaram (o resultado pode chegar antes do `push`). */
const finished = new Set<string>();
/** Já foram para o editor nesta sessão: uma leitura do disco atrasada
 * (antes de `mailUnsentTaken` apagar) não os devolve de novo. */
const inEditor = new Set<string>();

function giveBack(r: Returned) {
  if (inEditor.has(r.holdId) || outbox.returned.some((x) => x.holdId === r.holdId)) return;
  outbox.returned.push(r);
}

/** Contas cuja espera esta janela acompanha. */
const watched = new Set<string>();
const refreshSeq = new Map<string, number>();

/** Relê do backend os envios da conta ainda na espera: a fila é do
 * backend, então o "Desfazer" aparece em qualquer janela da conta (a
 * principal ou a separada) e some quando outra desfaz ou ele sai. */
export async function refreshWaiting(id: string) {
  watched.add(id);
  const seq = (refreshSeq.get(id) ?? 0) + 1;
  refreshSeq.set(id, seq);
  const list = await api.mailSendWaiting(id).catch(() => null);
  if (!list || refreshSeq.get(id) !== seq) return;
  const now = Date.now();
  outbox.pending = [
    ...outbox.pending.filter((p) => p.id !== id),
    ...list
      .filter((w) => !finished.has(w.holdId))
      .map((w) => ({ holdId: w.holdId, id, subject: w.subject, until: now + w.leftMs })),
  ];
}

/** Liga os ouvintes do resultado dos envios e da espera (uma vez por
 * janela). */
export function startOutbox() {
  started ??= Promise.all([
    onMailSend((o) => {
      finished.add(o.holdId);
      outbox.pending = outbox.pending.filter((p) => p.holdId !== o.holdId);
      if (o.error && o.draft) {
        // Pode ter saído: aviso (não erro) para conferir antes de mandar de novo.
        const notice = o.maybeSent ? maybeSentNotice(o.error) : o.error;
        giveBack({ holdId: o.holdId, id: o.id, draft: o.draft, notice, error: !o.maybeSent });
      } else if (!o.error) {
        outbox.sent = { id: o.id, n: ++sentCount };
      }
    }),
    onMailOutbox((id) => {
      if (watched.has(id)) void refreshWaiting(id);
    }),
  ]);
  return started;
}

/** Confere e agenda; erro de validação sobe para o editor. Devolve o
 * identificador do envio na espera, ou null quando o editor foi pausado. */
export async function queueSend(id: string, draft: MailDraft, active: () => boolean): Promise<string | null> {
  await startOutbox();
  if (!active()) return null;
  watched.add(id);
  const hold = await api.mailSendLater(id, draft);
  if (finished.has(hold.holdId) || outbox.pending.some((p) => p.holdId === hold.holdId)) return hold.holdId;
  outbox.pending.push({
    holdId: hold.holdId,
    id,
    subject: draft.subject,
    until: Date.now() + hold.secs * 1000,
  });
  return hold.holdId;
}

/** Envio que entrou na espera por outro caminho ("Enviar agora" de um
 * agendado, spec 41): a barra do "Desfazer" mostra. */
export async function trackHold(id: string, subject: string, hold: { holdId: string; secs: number }) {
  await startOutbox();
  watched.add(id);
  if (finished.has(hold.holdId) || outbox.pending.some((p) => p.holdId === hold.holdId)) return;
  outbox.pending.push({ holdId: hold.holdId, id, subject, until: Date.now() + hold.secs * 1000 });
}

/** Desfaz; `false` se o e-mail já saiu. */
export async function undoSend(holdId: string): Promise<boolean> {
  const p = outbox.pending.find((x) => x.holdId === holdId);
  const draft = await api.mailSendCancel(holdId);
  if (!draft) return false;
  finished.add(holdId);
  outbox.pending = outbox.pending.filter((x) => x.holdId !== holdId);
  if (p) giveBack({ holdId, id: p.id, draft, notice: "", error: false });
  return true;
}

/** Busca os e-mails guardados da conta que ainda não voltaram ao editor
 * e os que ainda estão na espera. */
export async function loadUnsent(id: string) {
  void refreshWaiting(id);
  const list = await api.mailUnsent(id);
  for (const u of list) {
    giveBack({
      holdId: u.holdId,
      id,
      draft: u.draft,
      notice: u.maybeSent
        ? u.error
          ? maybeSentNotice(u.error)
          : t("O app fechou durante o envio deste e-mail. Confira em Enviados antes de mandar de novo.")
        : (u.error ?? t("Este e-mail não foi enviado.")),
      error: !u.maybeSent && !!u.error,
    });
  }
}

/** O servidor recebeu o e-mail e não respondeu: pode ter saído. */
function maybeSentNotice(error: string): string {
  return t("O servidor não confirmou o envio ({erro}). Ele pode ter saído: confira em Enviados antes de mandar de novo.", { erro: error });
}

/** Tira o próximo e-mail devolvido da conta, se houver. */
export function takeReturned(id: string, allow:(r:Returned)=>boolean=()=>true): Returned | null {
  const i = outbox.returned.findIndex((r) => r.id === id && allow(r));
  if (i < 0) return null;
  const [r] = outbox.returned.splice(i, 1);
  inEditor.add(r.holdId);
  return r;
}

/** O e-mail já está no editor: o backend pode apagar a cópia guardada. */
export function releaseReturned(r: Returned) {
  api.mailUnsentTaken(r.holdId).catch(() => {});
}
