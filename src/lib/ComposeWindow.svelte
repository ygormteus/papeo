<script lang="ts">
  // Editor de e-mail em janela própria (spec 38, R4–R6): a mesma interface,
  // montando só o editor (`src/main.ts`, `__PAPEO_VIEW = "compose"`). O
  // conteúdo inicial vem do backend uma vez (`mail_compose_start`).
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { Send } from "@lucide/svelte";
  import { matchesScope, sameIdentity } from "./communication/records";
  import MailComposer, { type ComposeStart } from "./MailComposer.svelte";
  import { setLang, t } from "./i18n.svelte";
  import { api, EMPTY_SNAPSHOT, errorMessage, fresher, MAIL_COMPOSE_CLOSE, onState, type Snapshot } from "./api";
  import { outbox, releaseReturned, startOutbox, takeReturned, undoSend } from "./outbox.svelte";

  import { provideWindowLock } from "./communication/windowLock";
  let snap = $state<Snapshot>(EMPTY_SNAPSHOT);
  provideWindowLock(() => snap.locked);
  $effect(() => setLang(snap.lang));

  let id = $state("");
  let start = $state<ComposeStart | null>(null);
  /** Troca a cada editor novo (e-mail que voltou do "Desfazer"). */
  let round = $state(0);
  let failed = $state("");
  let composer = $state<MailComposer>();
  const service = $derived(snap.services.find((s) => s.id === id) ?? null);
  const paused = $derived(snap.locked || !service?.inMode || !service.reader);

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  let systemIsDark = $state(systemDark.matches);
  const appearance = $derived(snap.settings.appearance);
  $effect(() => {
    document.documentElement.dataset.theme =
      appearance === "system" ? (systemIsDark ? "dark" : "light") : appearance;
  });
  $effect(() => {
    document.title = service ? t("Escrever — {conta}", { conta: service.name }) : t("Escrever e-mail");
  });

  let toast = $state("");
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  function showToast(text: string) {
    toast = text;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = ""), 5000);
  }

  function blockFiles(e: DragEvent) {
    if (!e.defaultPrevented && e.dataTransfer?.types.includes("Files")) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "none";
    }
  }

  function done() {
    api.mailComposeClose().catch((err) => showToast(errorMessage(err)));
  }

  // Texto não salvo: o backend não deixa o fechar da janela passar por
  // cima do "Fechar" do editor (R6).
  let dirty = false;
  function meta(m: { dirty: boolean }) {
    if (m.dirty === dirty) return;
    dirty = m.dirty;
    api.mailComposeDirty(dirty).catch(() => {});
  }

  // Envio com espera (spec 16): a janela fica com o "Desfazer" do próprio
  // envio até ele sair. Desfeito aqui, volta a este editor; com falha,
  // volta numa aba do leitor (o aviso chega a todas as janelas, R4).
  let queued = $state(false);
  let holdId = $state("");
  let undone = false;
  const waiting = $derived(outbox.pending.filter((p) => p.holdId === holdId));
  let now = $state(Date.now());
  $effect(() => {
    if (!waiting.length) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 250);
    return () => clearInterval(timer);
  });
  $effect(() => {
    // Com um "Desfazer" em curso, espera a resposta dele (o e-mail volta
    // por ela, que pode chegar depois do aviso de mudança na espera).
    if (!queued || waiting.length || undoing) return;
    const mine = undone ? outbox.returned.find((x) => x.holdId === holdId) : undefined;
    const r = mine && service && (!mine.draft.owner || matchesScope(service,mine.draft.owner)) ? takeOwn(mine.holdId) : null;
    if (!r) {
      done();
      return;
    }
    const d = r.draft;
    start = {
      owner:d.owner,
      to: d.to.join(", "),
      cc: d.cc.join(", "),
      bcc: d.bcc.join(", "),
      subject: d.subject,
      body: d.body,
      bodyHtml: d.bodyHtml ?? null,
      inReplyTo: d.inReplyTo ?? null,
      references: d.references ?? [],
      replyFolder: d.replyFolder ?? null,
      replyUid: d.replyUid ?? null,
      replyValidity: d.replyValidity ?? null,
      attachments: d.attachments,
      draftToken: d.draftToken ?? null,
      replaces: d.replaces ?? null,
      receipt: d.receipt ?? false,
      delivery: d.delivery ?? false,
      from: d.from ?? null,
      remindDays: d.remindDays ?? null,
      unsaved: true,
      notice: r.notice,
      noticeError: r.error,
    };
    releaseReturned(r);
    queued = false;
    undone = false;
    holdId = "";
    round++;
  });
  /** Tira da lista de devolvidos só o envio desta janela. */
  function takeOwn(hold: string) {
    const i = outbox.returned.findIndex((x) => x.holdId === hold);
    if (i < 0) return null;
    // `takeReturned` tira o primeiro da conta: põe este na frente.
    const [r] = outbox.returned.splice(i, 1);
    outbox.returned.unshift(r);
    return takeReturned(r.id);
  }

  let undoing = $state("");
  async function undo(hold: string) {
    if (undoing) return;
    undoing = hold;
    undone = true;
    try {
      if (!(await undoSend(hold))) {
        undone = false;
        showToast(t("O e-mail já foi enviado."));
      }
    } catch (err) {
      showToast(errorMessage(err));
    } finally {
      undoing = "";
    }
  }

  onMount(() => {
    const onScheme = (e: MediaQueryListEvent) => (systemIsDark = e.matches);
    systemDark.addEventListener("change", onScheme);
    void startOutbox();
    const stateEvents = onState(() => snap, (s) => (snap = fresher(s, snap)));
    void stateEvents
      .then(() => api.getState())
      .then((s) => (snap = fresher(s, snap)))
      .catch((err) => (failed = errorMessage(err)));
    api
      .mailComposeStart()
      .then((o) => {
        id = o.id;
        start = o.start as ComposeStart;
      })
      .catch((err) => (failed = errorMessage(err)));
    const unlisten = [
      stateEvents,
      // Fechar pela barra da janela (ou sair do app): o "Fechar" do
      // editor, que salva antes; com o envio na espera, fecha já.
      listen(MAIL_COMPOSE_CLOSE, async () => {
        if (!composer || queued) return done();
        // Não fechou (erro ao salvar): uma saída do app em andamento para.
        if (!(await composer.requestClose())) api.mailComposeDirty(dirty, true).catch(() => {});
      }),
    ];
    return () => {
      systemDark.removeEventListener("change", onScheme);
      unlisten.forEach((p) => p.then((off) => off()));
      clearTimeout(toastTimer);
    };
  });
</script>

<!-- Arquivo solto fora do editor não abre na janela (spec 64, R8). -->
<svelte:window ondragover={blockFiles} ondrop={blockFiles} />

<!-- Bloqueado: a janela some (backend) e o editor fica montado, inerte;
     desmontar salvaria e perderia o que está na tela (R6). -->
<main class="compose-window" inert={snap.locked} style:visibility={snap.locked ? "hidden" : undefined}>
  {#if failed}
    <p class="note" role="alert">{failed}</p>
  {:else if start?.owner && (!service || !sameIdentity(service, start.owner))}
    <p class="note" role="alert">{t("A conta original mudou ou saiu deste modo. O envio e o salvamento estão bloqueados.")}</p>
  {:else if start && service?.mail}
    {#if paused && !snap.locked}
      <p class="note" role="alert">{t("A conta original mudou ou saiu deste modo. O envio e o salvamento estão bloqueados.")}</p>
    {/if}
    {#if queued}
      <ul style:visibility={paused ? "hidden" : undefined} inert={paused} class="sending" aria-label={t("Envios em espera")}>
        {#each waiting as p (p.holdId)}
          <li role="status">
            <Send size={14} />
            <span class="what">{t("Enviando")} <strong>{p.subject || t("(sem assunto)")}</strong></span>
            <span class="secs">{t("em {n} s", { n: Math.max(0, Math.ceil((p.until - now) / 1000)) })}</span>
            <button class="btn" onclick={() => undo(p.holdId)} disabled={undoing === p.holdId}>{t("Desfazer")}</button>
          </li>
        {/each}
      </ul>
    {:else}
      <div class="zoom" inert={paused} style:visibility={paused ? "hidden" : undefined} style:zoom={service.zoom}>
        {#key round}
          <MailComposer
            bind:this={composer}
            {service}
            {start}
            undoSecs={snap.settings.mailUndoSecs}
            onclose={done}
            onmeta={meta}
            onscheduled={() => {
              meta({ dirty: false });
              done();
            }}
            onsent={(isQueued, hold) => {
              meta({ dirty: false });
              if (isQueued && hold) {
                holdId = hold;
                queued = true;
              } else done();
            }}
          />
        {/key}
      </div>
    {/if}
  {:else if start && snap.rev}
    <p class="note">{t("Esta conta não tem mais o leitor de e-mail do Papeo.")}</p>
  {/if}
</main>

{#if toast && !paused}
  <div class="toast" role="status"><span>{toast}</span></div>
{/if}

<style>
  .compose-window {
    position: fixed;
    inset: 0;
    background: var(--bg);
    color: var(--text);
  }

  .zoom {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
  }

  .note {
    display: grid;
    place-items: center;
    height: 100%;
    margin: 0;
    padding: 0 24px;
    text-align: center;
    color: var(--text-muted);
  }

  .sending {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 8px;
    height: 100%;
    margin: 0;
    padding: 0 24px;
    list-style: none;
  }
  .sending li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 10px 10px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    font-size: 13px;
  }
  .sending .what {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sending .secs {
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .toast {
    position: fixed;
    left: 50%;
    bottom: 20px;
    transform: translateX(-50%);
    max-width: min(560px, calc(100vw - 32px));
    padding: 10px 14px;
    border-radius: 10px;
    background: var(--primary);
    color: var(--primary-text);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.25);
    z-index: 50;
  }
</style>
