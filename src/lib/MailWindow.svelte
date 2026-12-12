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

  let snap = $state<Snapshot>(EMPTY_SNAPSHOT);
  $effect(() => setLang(snap.lang));

  let opening = $state<MailViewOpening | null>(null);
  let failed = $state("");
  let showImages = $state(false);
  const message = $derived(opening?.message ?? null);
  const service = $derived(snap.services.find((s) => s.id === opening?.id) ?? null);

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
    api.mailComposeWindow(opening.id, start).catch(fail);
  }
  function compose(to: string) {
    if (!opening) return;
    api.mailComposeWindow(opening.id, { to, body: signature }).catch(fail);
  }

  // ---- Anexos

  let viewing = $state<number | null>(null);
  let savingAll = $state(false);
  async function saveAttachment(index: number) {
    if (!opening) return;
    try {
      const path = await api.mailSaveAttachment(opening.id, opening.folder, opening.message.uid, index, opening.gen);
      showToast(t("Anexo salvo: {nome}", { nome: path.split(/[\\/]/).pop() ?? path }));
    } catch (err) {
      fail(err);
    }
  }
  /** Transcreve o anexo de áudio (spec 59). */
  function transcribeAttachment(index: number, ticket: number): Promise<string> {
    const o = opening;
    if (!o) return Promise.reject(t("Mensagem não encontrada."));
    return api.mailTranscribe(o.id, o.folder, o.message.uid, index, o.gen, ticket);
  }

  async function openAttachment(index: number) {
    if (!opening || viewing !== null) return;
    viewing = index;
    try {
      const o = opening;
      const shown = await api.mailPreviewAttachment(o.id, o.folder, o.message.uid, index, o.gen);
      if (!shown) await saveAttachment(index);
    } catch (err) {
      fail(err);
    } finally {
      viewing = null;
    }
  }
  async function saveAll() {
    if (!opening || savingAll) return;
    savingAll = true;
    try {
      const m = opening.message;
      const dir = await api.mailSaveAttachments(
        opening.id,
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
  let printWanted = false;

  function print() {
    if (!message || !service?.mail || snap.locked) return;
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
      if (printReady) firePrint();
      else printWanted = true;
      return;
    }
    // Quadro novo: imprime quando ele (e as imagens dele) terminar de carregar.
    printReady = false;
    printWanted = true;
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
    if (!printWanted) return;
    printWanted = false;
    firePrint();
  }
  function firePrint() {
    // Bloqueado no meio do caminho: nada sai (R6).
    if (snap.locked) return;
    if (toast === t("Preparando a impressão…")) toast = "";
    if (isMac) {
      api.mailViewPrint().catch(fail);
      return;
    }
    try {
      printFrame?.contentWindow?.print();
    } catch (err) {
      fail(err);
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

  function load() {
    api
      .mailViewStart()
      .then((o) => {
        showImages = o.showImages;
        opening = o;
        autoPrint = o.print;
      })
      .catch((err) => {
        // Outra busca já trouxe a mensagem (esta chegou depois): nada a dizer.
        if (!opening) failed = errorMessage(err);
      });
  }
  // Aberta com o Papeo bloqueado (ou bloqueado no meio): a mensagem fica
  // no backend; ao desbloquear, busca de novo.
  let sawLocked = false;
  $effect(() => {
    if (snap.locked) {
      sawLocked = true;
      return;
    }
    if (!sawLocked) return;
    sawLocked = false;
    if (!opening) {
      failed = "";
      load();
    }
  });
  // "Abrir já imprimindo": assim que a conta (e o idioma) chegarem.
  let autoPrint = $state(false);
  $effect(() => {
    if (!autoPrint || !message || !service?.mail || snap.locked) return;
    autoPrint = false;
    print();
  });

  onMount(() => {
    const onScheme = (e: MediaQueryListEvent) => (systemIsDark = e.matches);
    systemDark.addEventListener("change", onScheme);
    api
      .getState()
      .then((s) => (snap = fresher(s, snap)))
      .catch(() => {});
    load();
    const unlisten = onState(() => snap, (s) => (snap = fresher(s, snap)));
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
  {:else if message && snap.rev}
    <p class="note">{t("Esta conta não tem mais o leitor de e-mail do Papeo.")}</p>
  {/if}
</main>
{#if printDoc}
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
{#if toast}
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
