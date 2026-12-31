<script lang="ts">
  import { untrack } from "svelte";
  import { eventTask, invitationTime, type InvitationAnswer } from "./invitation";
  import AssistButton from "../communication/AssistButton.svelte";
  import FollowButton from "../communication/FollowButton.svelte";
  import type { ServiceView } from "../api";
  import {
    AlarmClock,
    Archive,
    ArrowLeft,
    AudioLines,
    Ban,
    CalendarPlus,
    Download,
    Flag,
    FolderInput,
    Forward,
    HardDriveDownload,
    Image,
    Inbox,
    LoaderCircle,
    MailCheck,
    MailOpen,
    MailX,
    Maximize2,
    PackageCheck,
    Paperclip,
    Printer,
    RefreshCw,
    Reply,
    ReplyAll,
    ShieldAlert,
    Trash2,
    WifiOff,
  } from "@lucide/svelte";
  import { locale, t, tk } from "../i18n.svelte";
  import AddressList from "../AddressList.svelte";
  import { api, errorMessage, type MailAddr, type MailDeliveryLine, type MailMessage, type MailRole, type MailSuspicion } from "../api";
  import { addr } from "./compose";
  import { pieces, size, who } from "./format";
  import { mailCsp } from "./print";
  import { isAudioFile } from "../audioFile";
  import TranscriptDialog from "../TranscriptDialog.svelte";

  let {
    message,
    role,
    follow,
    account,
    hasArchive,
    hasJunk,
    permanent,
    confirmDelete,
    hasPicked,
    viewing,
    savingAll,
    forwarding = false,
    showImages = $bindable(),
    trusted,
    onclose,
    onreply,
    onforward,
    onmove,
    onremove,
    onchoosemove,
    onmarkunread,
    ontoggleflag,
    oncompose,
    oncopied,
    onunsubscribe,
    onsaveall,
    onopenattachment,
    onsaveattachment,
    ontranscribe,
    ontrust,
    onshortcut,
    offline = false,
    onretry = () => {},
    windowed = false,
    onwindow = () => {},
    onprint = () => {},
    receiptBusy = false,
    onreceipt = () => {},
    inviteBusy = false,
    calendarBusy = false,
    oncalendar,
    onremember,
    oninvite,
    onsnooze,
  }: {
    message: MailMessage;
    /** Papel da pasta aberta. */
    role: MailRole | null | undefined;
    follow?: { service: ServiceView; folder: string; validity: number };
    /** Conta da mensagem, para conferir o remetente (spec 70). */
    account?: ServiceView;
    hasArchive: boolean;
    hasJunk: boolean;
    permanent: boolean;
    confirmDelete: boolean;
    /** Há mensagens escolhidas na lista (a confirmação é da barra delas). */
    hasPicked: boolean;
    /** Índice do anexo abrindo (`null`: nenhum). */
    viewing: number | null;
    savingAll: boolean;
    /** Buscando os anexos para encaminhar (spec 42, R27). */
    forwarding?: boolean;
    showImages: boolean;
    trusted: (email: string | undefined) => boolean;
    onclose: () => void;
    onreply: (all: boolean, suggestion?:string) => void;
    onforward: () => void;
    onmove: (uid: number, target: string, done: string) => void;
    onremove: (uid: number) => void;
    onchoosemove: (e: MouseEvent, uid: number) => void;
    onmarkunread: () => void;
    ontoggleflag: (uid: number) => void;
    /** Escritor para o endereço `to` (já formatado). */
    oncompose: (to: string) => void;
    oncopied: (email: string) => void;
    onunsubscribe: (target: string) => void;
    onsaveall: () => void;
    onopenattachment: (index: number) => void;
    onsaveattachment: (index: number) => void;
    /** Transcreve o anexo de áudio neste computador (spec 59). */
    ontranscribe?: (index: number, ticket: number) => Promise<string>;
    ontrust: (email: string, on: boolean) => void;
    /** Atalhos de teclado valem com o foco no corpo do e-mail também. */
    onshortcut: (e: KeyboardEvent) => void;
    /** Sem conexão com o servidor (spec 42): o que muda o servidor fica
     * desabilitado, com a razão na dica (R13). */
    offline?: boolean;
    /** "Tentar de novo" do aviso da cópia guardada. */
    onretry?: () => void;
    /** Mensagem em janela própria (spec 55): só responder e imprimir; o
     * que muda a caixa fica no leitor. */
    windowed?: boolean;
    /** "Abrir em outra janela" (só no leitor). */
    onwindow?: () => void;
    onprint?: () => void;
    /** Respondendo ao pedido de confirmação de leitura (spec 56). */
    receiptBusy?: boolean;
    /** Enviar (`true`) ou não a confirmação de leitura. */
    onreceipt?: (send: boolean) => void;
    /** Respondendo ao convite (spec 69). */
    inviteBusy?: boolean;
    calendarBusy?: boolean;
    /** Convite para a agenda do computador e para as tarefas (spec 74). */
    oncalendar?: () => void;
    onremember?: () => void;
    /** Aceitar, talvez ou recusar; ausente: sem botões. */
    oninvite?: (answer: InvitationAnswer) => void;
    /** Adiar (spec 68); ausente: a pasta não deixa. */
    onsnooze?: () => void;
  } = $props();

  const noNet = $derived(offline || !!message.offline);
  const why = $derived(t("Sem conexão com o servidor."));
  /** Dica: a razão quando desabilitado sem rede. */
  const tip = (label: string) => (noNet ? `${label} — ${why}` : label);
  const savedAt = $derived(
    message.savedAt ? new Date(message.savedAt * 1000).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" }) : "",
  );

  let frame: HTMLIFrameElement | undefined = $state();

  // Transcrição de anexo de áudio (spec 59): o texto vale enquanto esta
  // mensagem está aberta.
  let hearing = $state<{ index: number; name: string } | null>(null);
  let transcripts = $state<Record<number, string>>({});
  let transcriptsOf = "";
  $effect.pre(() => {
    // O UID se repete entre pastas: a mensagem é a mesma só com o resto igual.
    const now = `${message.uid}\n${message.messageId}\n${message.date}`;
    if (transcriptsOf === now) return;
    transcriptsOf = now;
    hearing = null;
    transcripts = {};
  });

  const m = $derived(message);

  // ---- Remetente que pede atenção (spec 70)

  let alert = $state<MailSuspicion | null>(null);
  let alertError = $state("");
  const sender = $derived(message.from[0]);
  const accountId = $derived(account?.id);
  // Muda só com o remetente ou a conta: a mesma mensagem refeita (estrela,
  // recibo) não repete a consulta.
  const asked = $derived(role === "sent" || role === "drafts" || !sender ? "" : `${accountId ?? ""}\n${sender.name}\n${sender.email}`);
  let alertSeq = 0;
  $effect(() => {
    const seq = ++alertSeq;
    alert = null;
    alertError = "";
    if (!asked) return;
    const from = untrack(() => ({ name: sender.name, email: sender.email }));
    const s = untrack(() => account);
    if (!s) return;
    api
      .mailSenderCheck(s, from)
      .then((found) => {
        if (seq === alertSeq) alert = found;
      })
      .catch(() => {});
  });
  async function knowSender() {
    if (!account || !sender) return;
    const seq = alertSeq;
    try {
      await api.mailSenderKnown(account, { name: sender.name, email: sender.email });
      if (seq === alertSeq) alert = null;
    } catch (err) {
      if (seq === alertSeq) alertError = errorMessage(err);
    }
  }

  const ANSWERS: { answer: InvitationAnswer; status: string; label: string; done: string }[] = [
    { answer: "accepted", status: "ACCEPTED", label: tk("Aceitar"), done: tk("Você aceitou.") },
    { answer: "tentative", status: "TENTATIVE", label: tk("Talvez"), done: tk("Você respondeu talvez.") },
    { answer: "declined", status: "DECLINED", label: tk("Recusar"), done: tk("Você recusou.") },
  ];
  const compose = (a: MailAddr) => oncompose(addr(a));

  // ---- Corpo do e-mail (HTML isolado num quadro sem scripts)

  // `overflow-wrap: break-word`, não `anywhere`: `anywhere` encolhe as
  // colunas das tabelas e quebra palavras no meio. `.papeo-body` leva o
  // fundo e o estilo do `<body>` do e-mail (spec 38).
  const srcdoc = $derived.by(() => {
    if (!message.html) return "";
    const csp = mailCsp(showImages);
    return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${csp}"><base target="_blank"><style>html,body{margin:0;background:#fff;color:#1f2328;font:14px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;overflow-wrap:break-word}html{height:100%}body{padding:16px;min-height:100%;box-sizing:border-box}body:has(>.papeo-body){padding:0}.papeo-body{padding:16px;min-height:100%;box-sizing:border-box}img{max-width:100%;height:auto}table{max-width:100%}pre{white-space:pre-wrap}</style></head><body>${message.html}</body></html>`;
  });

  /** Uma linha do relatório de entrega (spec 61, R5), nas palavras do Papeo;
   * o motivo é o texto do servidor, ou o código quando ele não veio. */
  function deliveryText(line: MailDeliveryLine): string {
    const endereco = line.recipient;
    const motivo = line.detail || line.status;
    switch (line.action) {
      case "delivered":
        return t("Entregue a {endereco}.", { endereco });
      case "relayed":
        return t("Repassada a um servidor que não confirma a entrega: {endereco}.", { endereco });
      case "expanded":
        return t("Entregue a uma lista: {endereco}.", { endereco });
      case "delayed":
        return t("Atrasada para {endereco}: o servidor ainda está tentando.", { endereco });
      default:
        return motivo
          ? t("Não entregue a {endereco}. Motivo informado: {motivo}", { endereco, motivo })
          : t("Não entregue a {endereco}.", { endereco });
    }
  }

  function link(href: string | null) {
    if (!href) return;
    if (/^mailto:/i.test(href)) {
      const raw = href.slice(7).split("?")[0] ?? "";
      // `%` solto no link do e-mail: usa o endereço como veio.
      let to = raw;
      try {
        to = decodeURIComponent(raw);
      } catch {
        /* endereço malformado */
      }
      oncompose(to);
    } else if (/^https?:/i.test(href)) {
      void api.openUrl(href);
    }
  }

  function frameLoaded() {
    const doc = frame?.contentDocument;
    if (!doc) return;
    // Links abrem no navegador (ou no escritor, se mailto:); nada navega aqui.
    doc.addEventListener("click", (e) => {
      const a = (e.target as Element | null)?.closest?.("a");
      if (!a) return;
      e.preventDefault();
      link(a.getAttribute("href"));
    });
    doc.addEventListener("submit", (e) => e.preventDefault());
    // Atalhos valem com o foco no corpo do e-mail também.
    doc.addEventListener("keydown", (e) => onshortcut(e));
  }
</script>

<div class="toolbar">
  {#if !windowed}<button class="icon-btn ghost back" onclick={onclose} aria-label={t("Voltar à lista")}><ArrowLeft size={17} /></button>{/if}
  {#if follow}
    {@const peer = (role === "sent" ? message.to : message.from)[0]?.email}
    <AssistButton service={follow.service}
      origin={{kind:"mail", folder:follow.folder, uid:message.uid, validity:follow.validity, messageId:message.messageId || null, peer:peer || null}}
      source={()=>message.text.trim() || frame?.contentDocument?.body?.innerText || ""}
      insert={windowed || role==="sent" ? undefined : value=>onreply(false,value)} />
    <FollowButton service={follow.service} title={message.subject} person={peer}
      origin={{kind:"mail", folder:follow.folder, uid:message.uid, validity:follow.validity, messageId:message.messageId || null, peer:peer || null}}
      initial={role === "sent" ? "waiting" : "reply"} />
  {/if}
  <button class="btn" onclick={() => onreply(false)}><Reply size={15} /> {t("Responder")}</button>
  <button class="icon-btn" onclick={() => onreply(true)} title={t("Responder a todos")} aria-label={t("Responder a todos")}><ReplyAll size={16} /></button>
  {#if !windowed}
  <button class="icon-btn" onclick={() => onforward()} disabled={forwarding} aria-busy={forwarding} title={t("Encaminhar")} aria-label={t("Encaminhar")}>
    {#if forwarding}<LoaderCircle size={16} class="spin" />{:else}<Forward size={16} />{/if}
  </button>
  {/if}
  <span class="sep"></span>
  <button class="icon-btn" onclick={() => onprint()} title={t("Imprimir")} aria-label={t("Imprimir")}><Printer size={16} /></button>
  {#if !windowed}
  <button class="icon-btn" onclick={() => onwindow()} title={t("Abrir em outra janela")} aria-label={t("Abrir em outra janela")}><Maximize2 size={16} /></button>
  {#if onsnooze}
    <button class="icon-btn" onclick={() => onsnooze()} title={t("Adiar")} aria-label={t("Adiar")}><AlarmClock size={16} /></button>
  {/if}
  {#if hasArchive && role !== "archive" && role !== "all"}
    <button class="icon-btn" disabled={noNet} onclick={() => onmove(m.uid, "role:archive", t("Arquivada."))} title={tip(t("Arquivar"))} aria-label={t("Arquivar")}><Archive size={16} /></button>
  {/if}
  {#if role === "junk"}
    <button class="icon-btn" disabled={noNet} onclick={() => onmove(m.uid, "role:inbox", t("Movida para a Caixa de Entrada."))} title={tip(t("Não é spam"))} aria-label={t("Não é spam")}><Inbox size={16} /></button>
  {:else if hasJunk}
    <button class="icon-btn" disabled={noNet} onclick={() => onmove(m.uid, "role:junk", t("Movida para o Spam."))} title={tip(t("Spam"))} aria-label={t("Marcar como spam")}><Ban size={16} /></button>
  {/if}
  <button
    class="icon-btn"
    class:danger={confirmDelete}
    disabled={noNet}
    onclick={() => onremove(m.uid)}
    title={tip(permanent ? (confirmDelete ? t("Clique de novo para excluir de vez") : t("Excluir de vez")) : t("Excluir"))}
    aria-label={permanent ? t("Excluir de vez") : t("Excluir")}
  >
    <Trash2 size={16} />
  </button>
  {#if confirmDelete && !hasPicked}<span class="confirm">{t("Clique de novo para excluir de vez")}</span>{/if}
  <button class="icon-btn" disabled={noNet} onclick={(e) => onchoosemove(e, m.uid)} title={tip(t("Mover para…"))} aria-label={t("Mover para…")}><FolderInput size={16} /></button>
  <button class="icon-btn" disabled={noNet} onclick={() => onmarkunread()} title={tip(t("Marcar como não lida"))} aria-label={t("Marcar como não lida")}><MailOpen size={16} /></button>
  <button
    class="icon-btn"
    class:pressed={m.flagged}
    disabled={noNet}
    onclick={() => ontoggleflag(m.uid)}
    title={tip(t("Estrela"))}
    aria-label={t("Estrela")}
    aria-pressed={m.flagged}
  >
    <Flag size={16} />
  </button>
  {/if}
</div>
<div class="scroll">
  {#if m.offline}
    <div class="offline" role="status">
      <WifiOff size={15} />
      <span>{t("Sem conexão — mostrando a cópia guardada em {data}", { data: savedAt })}</span>
      {#if !windowed}<button class="link-btn" onclick={() => onretry()}><RefreshCw size={13} /> {t("Tentar de novo")}</button>{/if}
    </div>
  {/if}
  <header class="head">
    <h2>{m.subject || t("(sem assunto)")}</h2>
    <div class="meta">
      <span class="from">
        {#if m.from.length}
          <AddressList list={m.from} full oncompose={compose} {oncopied} />
        {:else}<strong>{who(m.from[0])}</strong>{/if}
      </span>
      <span class="date">{m.date ? new Date(m.date * 1000).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" }) : ""}</span>
    </div>
    {#if m.unsubscribe && !windowed}
      {@const byMail = /^mailto:/i.test(m.unsubscribe)}
      <button class="link-btn unsubscribe" disabled={noNet && byMail} onclick={() => onunsubscribe(m.unsubscribe!)} title={noNet && byMail ? why : m.unsubscribe}>
        <MailX size={13} /> {t("Descadastrar desta lista")}
      </button>
    {/if}
    {#key m.uid}
      {#if m.to.length}<AddressList label={t("Para:")} list={m.to} oncompose={compose} {oncopied} />{/if}
      {#if m.cc.length}<AddressList label={t("Cc:")} list={m.cc} oncompose={compose} {oncopied} />{/if}
    {/key}
  </header>
  {#if alert && sender}
    <div class="images alert" role="alert">
      <ShieldAlert size={16} />
      <span>
        {alert.kind === "known"
          ? t("Este nome é o de alguém para quem você já escreveu, mas em {conhecido}. Esta mensagem veio de {endereco}.", { conhecido: alert.email, endereco: sender.email })
          : t("O nome mostra {mostrado}, mas a mensagem veio de {endereco}.", { mostrado: alert.email, endereco: sender.email })}
        {t("Desconfie de pedidos de dinheiro, senha ou código.")}
        {#if alertError}<em>{alertError}</em>{/if}
      </span>
      <button class="link-btn" onclick={knowSender}>{t("Conheço este endereço")}</button>
    </div>
  {/if}
  {#if m.invitation}
    {@const inv=m.invitation}
    {@const date=invitationTime(inv,locale())}
    <div class="invitation" role="group" aria-label={t("Convite de calendário")}>
      <strong>{inv.cancelled?t("Evento cancelado"):t("Convite de calendário")}{inv.title?" · "+inv.title:""}</strong>
      {#if date}
        <span>{date} · {inv.start.length===8?t("Dia inteiro"):t("Horário local")}</span>
      {:else}
        <span>{t("Fuso ou data não reconhecidos. Confira o convite original.")} {inv.start} {inv.zone}</span>
      {/if}
      {#if inv.location}<span>{inv.location}</span>{/if}
      {#if inv.recurring}<span>{t("Evento recorrente. Confira as demais datas no convite.")}</span>{/if}
      {#if !windowed && !inv.cancelled && (oncalendar || (onremember && eventTask(inv, "-")))}
        <div class="answers">
          {#if oncalendar}<button class="btn" disabled={calendarBusy || noNet} title={noNet ? why : undefined} onclick={oncalendar}><CalendarPlus size={15} /> {t("Adicionar à agenda")}</button>{/if}
          {#if onremember && eventTask(inv, "-")}<button class="btn" onclick={onremember}><AlarmClock size={15} /> {t("Criar lembrete")}</button>{/if}
        </div>
      {/if}
      {#if inv.reply && oninvite && !windowed}
        {@const now = ANSWERS.find((a) => a.status === inv.reply!.status.toUpperCase())}
        <div class="answers" aria-busy={inviteBusy}>
          {#each ANSWERS as a (a.answer)}
            <button class="btn" class:btn-primary={now === a} aria-pressed={now === a} disabled={inviteBusy || noNet} title={noNet ? why : undefined} onclick={() => oninvite(a.answer)}>{t(a.label)}</button>
          {/each}
          {#if inviteBusy}<LoaderCircle size={15} class="spin" />{:else if now}<span role="status">{t(now.done)}</span>{/if}
        </div>
        <span class="small">{t("A resposta vai de {de} para {organizador}. O evento não entra sozinho na sua agenda.", { de: inv.reply.from, organizador: inv.reply.organizer })}</span>
      {/if}
    </div>
  {/if}
  {#if m.receiptTo && !windowed && !noNet}
    <div class="images receipt" role="group" aria-label={t("Confirmação de leitura")} aria-busy={receiptBusy}>
      <MailCheck size={15} />
      <span>{t("{quem} pediu confirmação de leitura. Ela vai para {endereco}.", { quem: who(m.from[0]), endereco: m.receiptTo })}</span>
      <button class="link-btn" disabled={receiptBusy} onclick={() => onreceipt(true)}>{t("Enviar confirmação")}</button>
      <button class="link-btn" disabled={receiptBusy} onclick={() => onreceipt(false)}>{t("Não enviar")}</button>
    </div>
  {/if}
  {#if m.delivery?.length}
    <div class="delivery" role="group" aria-label={t("Relatório de entrega")}>
      <p class="delivery-title"><PackageCheck size={15} /> {t("Relatório de entrega: o que o servidor informou")}</p>
      <ul>
        {#each m.delivery as line, i (i)}
          <li class:failed={line.action === "failed"}>{deliveryText(line)}</li>
        {/each}
      </ul>
      <p class="delivery-hint">{t("É o que o servidor informou, não uma garantia do Papeo. O relatório original segue abaixo.")}</p>
    </div>
  {/if}
  {#if m.attachments.length > 1}
    <div class="all-attachments">
      <span>{t("{n} anexos", { n: m.attachments.length })}</span>
      <button class="link-btn" onclick={() => onsaveall()} disabled={savingAll || (noNet && m.attachments.some((a) => !a.stored))} title={noNet && m.attachments.some((a) => !a.stored) ? why : undefined}>
        <Download size={13} />
        {t("Baixar todos")}
      </button>
    </div>
  {/if}
  {#if m.attachments.length}
    <ul class="attachments">
      {#each m.attachments as a (a.index)}
        {@const off = noNet && !a.stored}
        <li class="attachment" class:busy={viewing === a.index}>
          <button class="open" disabled={off} onclick={() => onopenattachment(a.index)} title={off ? t("Anexo não guardado: precisa de conexão.") : t("Abrir {nome}", { nome: a.name })}>
            <Paperclip size={14} />
            <span class="name">{a.name}</span>
            <span class="size">{size(a.size)}</span>
            {#if a.stored}<span class="stored" title={t("Guardado para ler sem rede")} aria-label={t("Guardado para ler sem rede")}><HardDriveDownload size={13} /></span>{/if}
          </button>
          <button
            class="save"
            disabled={off}
            onclick={() => onsaveattachment(a.index)}
            title={off ? t("Anexo não guardado: precisa de conexão.") : t("Salvar em Downloads")}
            aria-label={t("Salvar {nome} em Downloads", { nome: a.name })}
          >
            <Download size={14} />
          </button>
          {#if ontranscribe && isAudioFile(a.name, a.mime)}
            <button
              class="save"
              disabled={off}
              onclick={() => (hearing = { index: a.index, name: a.name })}
              title={off ? t("Anexo não guardado: precisa de conexão.") : transcripts[a.index] ? t("Ver a transcrição") : t("Transcrever")}
              aria-label={t("Transcrever {nome}", { nome: a.name })}
            >
              <AudioLines size={14} />
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if m.html}
    {@const address = m.from[0]?.email}
    {#if m.hasRemote && !showImages}
      <div class="images">
        <Image size={15} /> {t("Imagens de fora bloqueadas (protegem você de rastreamento).")}
        <button class="link-btn" disabled={noNet} title={noNet ? why : undefined} onclick={() => (showImages = true)}>{t("Mostrar imagens")}</button>
        {#if address && !windowed}
          <button class="link-btn" onclick={() => ontrust(address, true)}>{t("Sempre mostrar de {endereco}", { endereco: address })}</button>
        {/if}
      </div>
    {:else if m.hasRemote && address && !windowed && trusted(address)}
      <div class="images">
        <Image size={15} /> {t("Imagens de {endereco} sempre aparecem.", { endereco: address })}
        <button class="link-btn" onclick={() => ontrust(address, false)}>{t("Parar de mostrar")}</button>
      </div>
    {/if}
    {#key srcdoc}
      <iframe
        bind:this={frame}
        class="body-frame"
        title={t("Conteúdo do e-mail")}
        sandbox="allow-same-origin"
        {srcdoc}
        onload={frameLoaded}
      ></iframe>
    {/key}
  {:else}
    <div class="text">
      {#each pieces(m.text) as p, i (i)}{#if p.url}<a href={p.url} onclick={(e) => { e.preventDefault(); link(p.url!); }}>{p.text}</a>{:else}{p.text}{/if}{/each}
    </div>
  {/if}
</div>

{#if hearing && ontranscribe}
  {@const asked = hearing}
  {@const transcribe = ontranscribe}
  <TranscriptDialog
    name={asked.name}
    text={transcripts[asked.index] ?? null}
    run={(ticket) => transcribe(asked.index, ticket)}
    ondone={(text) => (transcripts = { ...transcripts, [asked.index]: text })}
    onclose={() => (hearing = null)}
  />
{/if}

<style>
  .toolbar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
  }
  .toolbar .back {
    display: none;
  }
  .offline {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin: 12px 20px 0;
    padding: 8px 12px;
    border-radius: 8px;
    font-size: 13px;
    color: var(--warn-text);
    background: var(--warn-bg);
  }
  .stored {
    display: inline-flex;
    color: var(--text-muted);
  }
  .sep {
    flex: 1;
  }
  .confirm {
    font-size: 12px;
    color: var(--danger);
  }
  .icon-btn.danger {
    color: var(--danger);
    border-color: var(--danger);
  }
  .icon-btn.pressed {
    color: #e3a008;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow-y: auto;
  }
  .invitation {display:grid;gap:4px;flex:none;background:var(--bg-subtle);font-size:13px;border:1px solid var(--border);border-radius:10px;padding:12px 14px;margin:6px 20px;overflow-wrap:anywhere}
  .invitation span {color:var(--text-muted)}
  .answers {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 6px;
  }
  .invitation .small {
    font-size: 12px;
  }
  .head {
    padding: 16px 20px 10px;
  }
  .head h2 {
    margin: 0 0 10px;
    font-size: 18px;
    line-height: 1.3;
    overflow-wrap: anywhere;
  }
  .meta {
    display: flex;
    gap: 10px;
    justify-content: space-between;
    align-items: baseline;
    flex-wrap: wrap;
    font-size: 13.5px;
  }
  .head .from {
    min-width: 0;
  }
  .date {
    font-size: 12px;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .unsubscribe {
    margin-top: 4px;
  }
  .all-attachments {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 20px 6px;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .all-attachments .link-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12.5px;
  }
  .attachments {
    list-style: none;
    margin: 0;
    padding: 0 20px 10px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .attachment {
    display: flex;
    align-items: stretch;
    max-width: 320px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg-subtle);
    overflow: hidden;
  }
  .attachment.busy {
    opacity: 0.6;
  }
  .attachment button {
    display: flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: none;
    color: var(--text);
    font-size: 12.5px;
    cursor: pointer;
  }
  .attachment .open {
    min-width: 0;
    padding: 5px 9px;
  }
  .attachment .save {
    padding: 5px 8px;
    border-left: 1px solid var(--border);
    color: var(--text-muted);
  }
  .attachment button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .attachment .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .attachment .size {
    color: var(--text-faint);
  }
  .images {
    margin: 0 20px 10px;
    padding: 8px 12px;
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    border-radius: var(--radius-sm);
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-size: 12.5px;
  }
  /* Relatório de entrega (spec 61): uma linha por destinatário. */
  .delivery {
    margin: 0 20px 10px;
    padding: 8px 12px;
    border-radius: var(--radius-sm);
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .delivery p {
    margin: 0;
  }
  .delivery-title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 600;
  }
  .delivery ul {
    margin: 6px 0;
    padding-left: 23px;
    list-style: disc;
    color: var(--text);
  }
  .delivery li {
    overflow-wrap: anywhere;
  }
  .delivery li.failed {
    color: var(--danger);
  }
  .delivery-hint {
    font-size: 12px;
  }
  /* O texto fica ao lado do ícone e os botões descem se não couberem. */
  .images.alert {
    background: var(--warn-bg);
    color: var(--warn-text);
  }
  .alert span {
    overflow-wrap: anywhere;
  }
  .alert em {
    display: block;
  }
  .alert span,
  .receipt span {
    flex: 1 1 220px;
    min-width: 0;
  }
  .body-frame {
    flex: 1;
    min-height: 360px;
    width: 100%;
    border: 0;
    border-top: 1px solid var(--border);
    background: #fff;
  }
  .text {
    padding: 4px 20px 24px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 14px;
    line-height: 1.55;
  }
  @container reader (max-width: 700px) {
    .toolbar .back {
      display: inline-flex;
    }
  }
</style>
