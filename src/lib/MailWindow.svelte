<script lang="ts">
  // Mensagem de e-mail em janela própria (spec 55): a mesma interface,
  // montando só a mensagem (`src/main.ts`, `__PAPEO_VIEW = "mailview"`). A
  // mensagem já lida pelo leitor vem do backend uma vez (`mail_view_start`).
  import { onMount } from "svelte";
  import MailMessageView from "./mail/MailMessage.svelte";
  import { replyStart } from "./mail/compose";
  import { PRINT_HOST_ID, printBody, printDocument } from "./mail/print";
  import { locale, setLang, t } from "./i18n.svelte";
  import { api, EMPTY_SNAPSHOT, errorMessage, fresher, isMac, onState, type MailViewOpening, type Snapshot } from "./api";

  import { sameIdentity, matchesScope } from "./communication/records";
  import { provideWindowLock } from "./communication/windowLock";
  let snap = $state<Snapshot>(EMPTY_SNAPSHOT);
  provideWindowLock(() => snap.locked);
  $effect(() => setLang(snap.lang));

  let opening = $state<MailViewOpening | null>(null);
  let failed = $state("");
  let showImages = $state(false);
  const account = $derived(snap.services.find((s) => s.id === opening?.id));
  const service = $derived(
    !snap.locked && account?.mail && account.reader && opening?.owner && matchesScope(account, opening.owner)
      ? account : null,
  );
  const message = $derived(service ? opening?.message : null);

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  let systemIsDark = $state(systemDark.matches);
  const appearance = $derived(snap.settings.appearance);
  $effect(() => {
    document.documentElement.dataset.theme =
      appearance === "system" ? (systemIsDark ? "dark" : "light") : appearance;
  });
  // Com "proteger a tela", o assunto não vai para o título (barra de
  // tarefas), como no backend.
  $effect(() => {
    document.title = message && !snap.settings.protectScreen ? message.subject || t("(sem assunto)") : t("E-mail");
  });

  let toast = $state("");
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  function showToast(text: string) {
    toast = text;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = ""), 5000);
  }
  const fail = (err: unknown) => showToast(errorMessage(err));

  // ---- Responder e escrever (abrem o editor em janela, spec 38)

  const signature = $derived(service?.mail?.signature ? `\n\n-- \n${service.mail.signature}` : "");
  function reply(all: boolean) {
    if (!opening || !service?.mail) return;
    const start = replyStart(opening.message, all, {
      me: service.mail.user.toLowerCase(),
      aliases: service.mail.aliases,
      signature,
      folder: opening.folder,
      gen: opening.gen,
    });
    api.mailComposeWindow(opening.id, { ...start, owner: opening.owner }).catch(fail);
  }
  function compose(to: string) {
    if (!opening || !service) return;
    api.mailComposeWindow(opening.id, { to, body: signature, owner: opening.owner }).catch(fail);
  }

  // ---- Anexos

  let viewing = $state<number | null>(null);
  let savingAll = $state(false);
  async function saveAttachment(index: number) {
    if (!opening || !service) return;
    try {
      const path = await api.mailSaveAttachment(opening.owner, opening.folder, opening.message.uid, index, opening.gen);
      showToast(t("Anexo salvo: {nome}", { nome: path.split(/[\\/]/).pop() ?? path }));
    } catch (err) {
      fail(err);
    }
  }
  /** Transcreve o anexo de áudio (spec 59). */
  function transcribeAttachment(index: number, ticket: number): Promise<string> {
    const o = opening;
    if (!o || !service) return Promise.reject(t("Mensagem não encontrada."));
    return api.mailTranscribe(o.owner, o.folder, o.message.uid, index, o.gen, ticket);
  }

  async function openAttachment(index: number) {
    if (!service || !opening || viewing !== null) return;
    viewing = index;
    try {
      const o = opening;
      const shown = await api.mailPreviewAttachment(o.owner, o.folder, o.message.uid, index, o.gen);
      if (!shown) await saveAttachment(index);
    } catch (err) {
      fail(err);
    } finally {
      viewing = null;
    }
  }
  async function saveAll() {
    if (!service || !opening || savingAll) return;
    savingAll = true;
    try {
      const m = opening.message;
      const dir = await api.mailSaveAttachments(
        opening.owner,
        opening.folder,
        m.uid,
        m.attachments.map((a) => a.index),
        m.subject,
        opening.gen,
      );
      showToast(t("{n} anexos salvos em {pasta}", { n: m.attachments.length, pasta: dir.split(/[\\/]/).pop() ?? dir }));
    } catch (err) {
      fail(err);
    } finally {
      savingAll = false;
    }
  }

  // ---- Imprimir (R4, R5)
  //
  // A página de impressão (cabeçalho + corpo) vai num quadro à parte, fora
  // da tela, com as mesmas proteções do corpo. No Windows imprime-se o
  // quadro (`contentWindow.print()`), que pagina o e-mail como documento
  // próprio; no macOS o WKWebView não tem `print()` pelo JavaScript, então
  // o backend imprime a janela e o CSS de impressão troca a tela pelo quadro.
  //
  // O corpo em HTML entra numa raiz isolada (shadow root) depois de o
  // quadro carregar: o CSS do e-mail não alcança o cabeçalho.

  /** Espera das imagens do corpo antes de imprimir sem elas. */
  const PRINT_IMAGES_MS = 8000;

  let printDoc = $state("");
  let printFrame: HTMLIFrameElement | undefined = $state();
  let printHeight = $state(0);
  let printReady = false;
  let printSeq = 0;
  let pendingPrint: { seq: number; ready: Promise<boolean> } | null = null;

  function print(automatic = false) {
    if (!message || !service?.mail || snap.locked) return;
    const seq = ++printSeq;
    pendingPrint = {
      seq,
      ready: api.mailViewPrint(automatic ? "automatic" : "manual", seq).catch((err) => {
        if (seq === printSeq && service) fail(err);
        return false;
      }),
    };
    const doc = printDocument(message, {
      showImages,
      date: message.date ? new Date(message.date * 1000).toLocaleString(locale(), { dateStyle: "long", timeStyle: "short" }) : "",
      labels: {
        from: t("De:"),
        to: t("Para:"),
        cc: t("Cc:"),
        date: t("Data:"),
        attachments: t("Anexos:"),
        noSubject: t("(sem assunto)"),
      },
    });
    if (doc === printDoc && printImages === showImages) {
      // A mesma página: imprime já, ou assim que ela terminar de montar.
      if (printReady) void firePrint();
      return;
    }
    // Quadro novo: imprime quando ele (e as imagens dele) terminar de carregar.
    printReady = false;
    printImages = showImages;
    printDoc = doc;
    showToast(t("Preparando a impressão…"));
  }
  /** Com que escolha de imagens o quadro atual foi montado. */
  let printImages = false;

  async function printLoaded(e: Event) {
    const frame = e.currentTarget as HTMLIFrameElement;
    const doc = frame.contentDocument;
    const html = message?.html;
    const host = doc?.getElementById(PRINT_HOST_ID);
    if (host && html && !host.shadowRoot) {
      const root = host.attachShadow({ mode: "open" });
      root.innerHTML = printBody(html);
      // As imagens do corpo começam a carregar agora; sem elas a altura
      // medida e o papel sairiam errados.
      const waits = [...root.querySelectorAll("img")].map((img) => (img.complete ? null : new Promise((done) => {
        img.addEventListener("load", done, { once: true });
        img.addEventListener("error", done, { once: true });
      })));
      await Promise.race([Promise.all(waits), new Promise((done) => setTimeout(done, PRINT_IMAGES_MS))]);
    }
    // Trocado por outro quadro enquanto as imagens chegavam.
    if (frame !== printFrame) return;
    printReady = true;
    printHeight = doc?.documentElement.scrollHeight ?? 0;
    await firePrint();
  }
  async function firePrint() {
    const job = pendingPrint;
    const frame = printFrame;
    if (!service || !frame || !job) return;
    pendingPrint = null;
    const current = () => job.seq === printSeq && frame === printFrame && !!service;
    if (toast === t("Preparando a impressão…")) toast = "";
    try {
      if (!(await job.ready) || !current()) return;
      const allowed = await api.mailViewPrint("finish", job.seq);
      if (allowed && !isMac && current()) frame.contentWindow?.print();
    } catch (err) {
      if (current()) fail(err);
    }
  }

  /** Ctrl+P (⌘P): imprime a mensagem; vale com o foco no corpo também. A
   * tecla nunca chega à impressão do navegador, que imprimiria a janela. */
  function key(e: KeyboardEvent) {
    if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "p") return;
    if (e.defaultPrevented) return;
    e.preventDefault();
    if (!e.repeat) print();
  }

  // Só o backend sabe se o pacote ainda pode ser entregue. A janela pode
  // receber apenas o estado restaurado, sem o evento que iniciou a pausa.
  let waitingFor = $state("");
  let finished = $state(false);
  let loading = $state(false);
  let requested = 0;
  let rechecked = false;
  // Não se conhece a conta até a resposta do IPC. Guarde apenas os IDs
  // cujo acesso foi contínuo enquanto a mensagem estava a caminho.
  let printable: Set<string> | null = null;
  async function load(revision: number) {
    requested = revision;
    loading = true;
    try {
      const o = await api.mailViewStart();
      if ("waitingFor" in o) {
        waitingFor = o.waitingFor;
        printable?.delete(o.waitingFor);
        if (snap.rev === revision && !rechecked) {
          // A consulta também publica uma revisão. Só a faça uma vez
          // por pausa, inclusive se a volta já tiver sido agrupada.
          rechecked = true;
          const current = await api.getState().catch(() => null);
          if (current) snap = fresher(current, snap);
          if (snap.rev === revision) requested = 0;
        }
        return;
      }
      finished = true;
      failed = "";
      waitingFor = "";
      showImages = o.showImages;
      opening = o;
      autoPrint = o.print && !!printable?.has(o.id);
      printable = null;
    } catch (err) {
      finished = true;
      failed = errorMessage(err);
    } finally {
      loading = false;
    }
  }
  $effect(() => {
    if (finished || !snap.rev) return;
    const allowed = new Set(snap.locked ? [] : snap.services.filter((s) => s.mail && s.reader && s.inMode).map((s) => s.id));
    if (!printable) printable = allowed;
    else for (const id of printable) if (!allowed.has(id)) printable.delete(id);
    if (waitingFor && !allowed.has(waitingFor)) {
      rechecked = false;
      return;
    }
    if (loading || snap.locked || snap.rev <= requested) return;
    void load(snap.rev);
  });
  // "Abrir já imprimindo": assim que a conta (e o idioma) chegarem.
  let autoPrint = $state(false);
  $effect(() => {
    if (!opening || !snap.rev || service) return;
    // PIN e modo são temporários. Uma conta substituída, mesmo que reuse o
    // id, perde definitivamente o corpo e os dados da impressão.
    autoPrint = false;
    printSeq++;
    pendingPrint = null;
    printReady = false;
    printDoc = "";
    toast = "";
    if (!snap.locked && (!opening.owner || !account?.mail || !sameIdentity(account, opening.owner))) {
      opening = null;
      failed = t("Esta conta não tem mais o leitor de e-mail do Papeo.");
    }
  });
  $effect(() => {
    if (!autoPrint || !message || !service?.mail || snap.locked) return;
    autoPrint = false;
    print(true);
  });

  onMount(() => {
    const onScheme = (e: MediaQueryListEvent) => (systemIsDark = e.matches);
    systemDark.addEventListener("change", onScheme);
    // A inscrição vem antes da leitura inicial. Uma troca de conta
    // durante a criação da janela também precisa chegar a esta tela.
    const unlisten = onState(() => snap, (s) => (snap = fresher(s, snap)));
    void unlisten
      .then(() => api.getState())
      .then((s) => (snap = fresher(s, snap)))
      .catch((err) => (failed = errorMessage(err)));
    return () => {
      systemDark.removeEventListener("change", onScheme);
      void unlisten.then((off) => off());
      clearTimeout(toastTimer);
    };
  });
</script>

<svelte:window onkeydown={key} />

<!-- Bloqueado: a janela some (backend) e a mensagem fica inerte. -->
<main class="mail-window" inert={snap.locked} style:visibility={snap.locked ? "hidden" : undefined}>
  {#if failed}
    <p class="note" role="alert">{failed}</p>
  {:else if message && service?.mail}
    <div class="zoom" style:zoom={service.zoom}>
      <MailMessageView
        windowed
        account={service}
        {message}
        role={null}
        hasArchive={false}
        hasJunk={false}
        permanent={false}
        confirmDelete={false}
        hasPicked={false}
        {viewing}
        {savingAll}
        bind:showImages
        trusted={() => false}
        onclose={() => {}}
        onreply={reply}
        onforward={() => {}}
        onmove={() => {}}
        onremove={() => {}}
        onchoosemove={() => {}}
        onmarkunread={() => {}}
        ontoggleflag={() => {}}
        oncompose={compose}
        oncopied={(email) => showToast(t("Endereço copiado: {endereco}", { endereco: email }))}
        onunsubscribe={() => {}}
        onsaveall={saveAll}
        onopenattachment={openAttachment}
        onsaveattachment={saveAttachment}
        ontranscribe={transcribeAttachment}
        ontrust={() => {}}
        onshortcut={key}
        onprint={print}
      />
    </div>
  {:else if (opening || waitingFor) && snap.rev && !snap.locked}
    <p class="note">{t("A mensagem aparecerá quando esta conta voltar ao leitor.")}</p>
  {/if}
</main>
{#if printDoc && service}
  {#key printDoc}
    <iframe
      bind:this={printFrame}
      class="print-frame"
      title={t("Página de impressão do e-mail")}
      aria-hidden="true"
      tabindex="-1"
      inert
      sandbox="allow-same-origin allow-modals"
      srcdoc={printDoc}
      style:--print-height={`${printHeight}px`}
      onload={printLoaded}
    ></iframe>
  {/key}
{/if}
{#if toast && service}
  <div class="toast" role="status"><span>{toast}</span></div>
{/if}

<style>
  .mail-window {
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
  /* Fora da tela, mas com largura de papel: a altura medida aqui é a que
     vale na impressão da janela (macOS). */
  .print-frame {
    position: fixed;
    left: -10000px;
    top: 0;
    width: 680px;
    height: 600px;
    border: 0;
    background: #fff;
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
  @media print {
    .mail-window,
    .toast {
      display: none;
    }
    .print-frame {
      position: static;
      display: block;
      width: 680px;
      height: var(--print-height);
    }
    :global(html),
    :global(body),
    :global(#app) {
      height: auto !important;
      overflow: visible !important;
      background: #fff !important;
    }
  }
</style>
