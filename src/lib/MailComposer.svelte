<script lang="ts" module>
  export interface ComposeStart {
    owner?:import("./communication/records").AccountScope|null;
    to?: string;
    cc?: string;
    subject?: string;
    body?: string;
    /** Texto com formatação (rascunho reaberto, e-mail que voltou). */
    bodyHtml?: string | null;
    inReplyTo?: string | null;
    references?: string[];
    replyFolder?: string | null;
    replyUid?: number | null;
    /** Geração da pasta da original (UIDVALIDITY). */
    replyValidity?: number | null;
    /** E-mail que voltou ao editor (desfeito, falhou ou sobrou). */
    bcc?: string;
    attachments?: { name: string; mime: string; data: string }[];
    /** Anexos da original encaminhada que não puderam vir, com a razão
     * (spec 42, R28): só aparecem; não vão no envio nem no rascunho. */
    unavailable?: { name: string; reason: string }[];
    /** Aviso no topo do editor; `noticeError` o mostra como erro. */
    notice?: string;
    noticeError?: boolean;
    /** Rascunho no servidor (spec 18): token das versões salvas e, para um
     * rascunho de outro programa, a mensagem que ele substitui. */
    draftToken?: string | null;
    replaces?: import("./api").MailRef | null;
    /** Veio de fora do servidor (desfeito, falha, sobra): conta como não
     * salvo, para fechar guardar nos Rascunhos. */
    unsaved?: boolean;
    /** Pede confirmação de leitura (spec 56). */
    receipt?: boolean;
    /** Pede confirmação de entrega (spec 61). */
    delivery?: boolean;
  }

  /** Tamanho aproximado do conteúdo em base64. */
  export function base64Size(data: string): number {
    const pad = data.endsWith("==") ? 2 : data.endsWith("=") ? 1 : 0;
    return Math.max(0, Math.floor((data.length * 3) / 4) - pad);
  }

  /** Separa endereços por vírgula ou ponto e vírgula (fora de aspas e `<>`). */
  export function splitAddresses(text: string): string[] {
    const out: string[] = [];
    let cur = "";
    let quoted = false;
    let angle = false;
    for (const ch of text) {
      if (ch === '"') quoted = !quoted;
      else if (ch === "<" && !quoted) angle = true;
      else if (ch === ">" && !quoted) angle = false;
      if ((ch === "," || ch === ";") && !quoted && !angle) {
        if (cur.trim()) out.push(cur.trim());
        cur = "";
      } else cur += ch;
    }
    if (cur.trim()) out.push(cur.trim());
    return out;
  }
</script>

<script lang="ts">
  import { Files } from "@lucide/svelte";
  import { lazy } from "./lazy.svelte";
  import { fingerprint, scopeOf, matchesScope } from "./communication/records";
  import { getWindowLock } from "./communication/windowLock";
  import { forgotAttachment } from "./communication/mail";
  import AddressInput from "./AddressInput.svelte";
  import MailEditor from "./MailEditor.svelte";
  import { CalendarClock, CircleAlert, Cloud, ExternalLink, LoaderCircle, MailCheck, PackageCheck, Paperclip, Send, Trash2, X } from "@lucide/svelte";
  import { locale, t, tk } from "./i18n.svelte";
  import { api, errorMessage, type CloudEntry, type MailDraft, type ServiceView } from "./api";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import { onDestroy, tick } from "svelte";
  import CloudPicker from "./files/CloudPicker.svelte";
  import CloudShareDialog from "./files/CloudShareDialog.svelte";
  import { queueSend } from "./outbox.svelte";
  import { badTime, scheduleTimes } from "./mail/schedule";
  import { dateKey, fromInputs, toTimeInput } from "./tasks";

  let {
    service,
    start,
    undoSecs,
    onclose,
    onsent,
    ondraftsaved,
    onpopout,
    onmeta,
    onscheduled,
  }: {
    service: ServiceView;
    start: ComposeStart;
    /** Espera para desfazer; 0 envia na hora. */
    undoSecs: number;
    onclose: () => void;
    /** `queued`: entrou na espera (ainda não saiu). */
    onsent: (queued: boolean, holdId?: string) => void;
    /** Rascunho salvo no servidor (para atualizar a pasta Rascunhos). */
    ondraftsaved?: () => void;
    /** "Abrir em janela separada" (spec 38, R5): `true` se a janela abriu
     * (o editor daqui termina sem salvar de novo). */
    onpopout?: (start: ComposeStart) => Promise<boolean>;
    /** Assunto, token do rascunho e se há texto não salvo (aba do leitor,
     * janela do editor; spec 38). */
    onmeta?: (m: { subject: string; token: string; dirty: boolean }) => void;
    /** Agendado (spec 41): o editor fecha com o aviso da hora. Sem isto, o
     * botão "Agendar envio" não aparece. */
    onscheduled?: (at: number) => void;
  } = $props();

  const MAX_TOTAL = 25 * 1024 * 1024;
  /** A assinatura formatada só sai se a de texto estiver intacta (spec 22). */
  const richIntact = $derived.by(() => {
    const sig = service.mail?.signature;
    if (!sig) return false;
    const text = body.replace(/\r\n/g, "\n");
    const marker = `-- \n${sig}`;
    let at = text.indexOf(marker);
    while (at !== -1) {
      const end = at + marker.length;
      if ((at === 0 || text[at - 1] === "\n") && (end === text.length || text[end] === "\n")) return true;
      at = text.indexOf(marker, at + 1);
    }
    return false;
  });

  // Prévia da assinatura formatada (o texto da caixa não mostra a logo):
  // pedida uma vez por editor aberto, num quadro sem scripts.
  let sigHtml = $state("");
  let sigHeight = $state(0);
  $effect(() => {
    const id = service.id;
    if (!service.signatureRich || !service.mail?.signature) return;
    let live = true;
    api
      .mailSignature(id)
      .then((s) => {
        if (live) sigHtml = s.html;
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  });
  const sigDoc = $derived(
    sigHtml
      ? `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: https: http:; style-src 'unsafe-inline'"><style>html,body{margin:0;background:#fff;color:#1f2328;font:13px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif}body{padding:8px 12px}img{max-width:100%;height:auto}</style></head><body>${sigHtml}</body></html>`
      : "",
  );
  function sigLoaded(e: Event) {
    const doc = (e.currentTarget as HTMLIFrameElement).contentDocument;
    sigHeight = Math.min(180, Math.ceil(doc?.documentElement.scrollHeight ?? 0));
  }

  // svelte-ignore state_referenced_locally
  let to = $state(start.to ?? "");
  // svelte-ignore state_referenced_locally
  let cc = $state(start.cc ?? "");
  // svelte-ignore state_referenced_locally
  let bcc = $state(start.bcc ?? "");
  // svelte-ignore state_referenced_locally
  let showCc = $state(!!start.cc || !!start.bcc);
  // svelte-ignore state_referenced_locally
  let subject = $state(start.subject ?? "");
  // svelte-ignore state_referenced_locally
  let body = $state(start.body ?? "");
  /** HTML do editor (com o marcador da assinatura) e se há formatação. */
  let bodyHtml = $state("");
  let rich = $state(false);
  // svelte-ignore state_referenced_locally
  let files = $state<{ name: string; mime: string; size: number; data: string }[]>(
    (start.attachments ?? []).map((a) => ({ ...a, size: base64Size(a.data) })),
  );
  // svelte-ignore state_referenced_locally
  let unavailable = $state(start.unavailable ?? []);
  /** Pedir confirmação de leitura (spec 56): desligado a cada e-mail novo. */
  // svelte-ignore state_referenced_locally
  let receipt = $state(start.receipt ?? false);
  /** Pedir confirmação de entrega (spec 61): desligado a cada e-mail novo. */
  // svelte-ignore state_referenced_locally
  let delivery = $state(start.delivery ?? false);
  let sending = $state(false);
  const templates = lazy(() => import("./communication/Templates.svelte"), false);
  let templateOwner = $state("");
  let attachmentAsk = $state<{at:number|null; key:string} | null>(null);
  // A confirmação vale só para este texto, destinatários e remetente.
  function confirmationKey() { return JSON.stringify([fingerprint(service),subject,body,to,cc,bcc]); }
  function checkAttachment(at:number|null,confirmed?:string) {
    if (forgotAttachment(subject,body,files.length) && confirmed !== confirmationKey()) {
      attachmentAsk = {at,key:confirmationKey()};
      sending=false;
      return false;
    }
    return true;
  }
  // svelte-ignore state_referenced_locally
  let error = $state(start.noticeError ? (start.notice ?? "") : "");
  // svelte-ignore state_referenced_locally
  const notice = start.noticeError ? "" : (start.notice ?? "");
  let picker: HTMLInputElement | undefined = $state();
  let bodyField: MailEditor | undefined = $state();
  let toField: HTMLInputElement | undefined = $state();

  const total = $derived(files.reduce((n, f) => n + f.size, 0));
  const empty = $derived(!to.trim() && !cc.trim() && !bcc.trim());

  // ---- Rascunho no servidor (spec 18)

  /** Atraso do salvamento automático depois da última mudança. */
  const AUTOSAVE_MS = 10_000;
  /** Erro do backend para conta sem pasta Rascunhos (`mailbox::NO_DRAFTS`). */
  const NO_DRAFTS = tk("Esta conta não tem pasta Rascunhos no servidor.");
  /** Token nascido aqui: um salvamento que falha no meio não cria cópias
   * com tokens diferentes. */
  function newToken() {
    const bytes = crypto.getRandomValues(new Uint8Array(12));
    return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  }
  // svelte-ignore state_referenced_locally
  let token = $state<string>(start.draftToken ?? newToken());
  // Conta fixa do editor (o leitor troca de conta desmontando o editor).
  // svelte-ignore state_referenced_locally
  const accountId = service.id;
  // svelte-ignore state_referenced_locally
  const owner = start.owner ?? scopeOf(service);
  const windowLocked = getWindowLock();
  const sameAccount = $derived(!windowLocked() && !!service.reader && matchesScope(service, owner));
  // Voltar ao modo anterior não retoma uma ação de envio, agendamento ou
  // descarte que ficou à espera de um anexo ou do salvamento do rascunho.
  let actionGeneration = 0;
  const currentAction = (ticket: number) => ticket === actionGeneration && sameAccount;
  onDestroy(() => { actionGeneration++; });
  $effect(() => {
    if (!sameAccount) {
      actionGeneration++;
      scheduling = false;
      templateOwner = "";
      attachmentAsk = null;
      cloudPicking = false;
      cloudLink = null;
    }
  });
  // svelte-ignore state_referenced_locally
  let replaces = $state(start.replaces ?? null);
  /** Estado do editor como foi salvo (ou como abriu): igual = nada a salvar. */
  const contentKey = () =>
    JSON.stringify([to, cc, bcc, subject, body, rich ? bodyHtml : "", files.map((f) => [f.name, f.size]), receipt, delivery]);
  // svelte-ignore state_referenced_locally
  let savedKey = $state(start.unsaved ? "" : contentKey());
  let savedAt = $state<Date | null>(null);
  let draftError = $state("");
  /** Já existe no servidor (aberto de lá ou salvo aqui): descartar apaga. */
  // svelte-ignore state_referenced_locally
  let onServer = !!start.draftToken || !!start.replaces;
  /** Conta sem pasta Rascunhos: para de salvar sozinho (R8). */
  let noDrafts = $state(false);
  /** Salvamento em curso (o envio e o fechamento esperam por ele). */
  let saving: Promise<boolean> | null = null;
  /** Conteúdo que o salvamento em curso está gravando. */
  let savingKey = "";
  /** Enviado ou descartado: nada mais a salvar. */
  let finished = false;
  const dirty = $derived(contentKey() !== savedKey);
  const hasContent = $derived(
    !!(to.trim() || cc.trim() || bcc.trim() || subject.trim() || body.trim() || files.length),
  );

  function draftOf(): MailDraft {
    return {
      owner,
      to: splitAddresses(to),
      cc: splitAddresses(cc),
      bcc: splitAddresses(bcc),
      subject,
      body,
      bodyHtml: rich ? bodyHtml : null,
      inReplyTo: start.inReplyTo ?? null,
      references: start.references ?? [],
      replyFolder: start.replyFolder ?? null,
      replyUid: start.replyUid ?? null,
      replyValidity: start.replyValidity ?? null,
      attachments: files.map(({ name, mime, data }) => ({ name, mime, data })),
      draftToken: token,
      replaces,
      receipt,
      delivery,
    };
  }

  /** Salva no servidor; `false` com erro (fica em `draftError`). Com um
   * salvamento em curso, espera por ele e salva de novo se o texto mudou
   * no meio (o fechamento depende disso); o erro dele também volta. Nunca
   * durante um envio (ele apaga o rascunho). */
  function saveDraft(): Promise<boolean> {
    if (finished) return Promise.resolve(true);
    if (!sameAccount) return Promise.resolve(false);
    if (saving) {
      const inFlight = savingKey;
      return saving.then((ok) => {
        if (finished || sending) return true;
        // Mudou depois do que estava sendo salvo: salva a versão nova.
        return contentKey() !== inFlight ? saveDraft() : ok;
      });
    }
    const key = contentKey();
    savingKey = key;
    const draft = draftOf();
    saving = (async () => {
      try {
        token = await api.mailSaveDraft(accountId, draft);
        replaces = null;
        onServer = true;
        savedKey = key;
        savedAt = new Date();
        draftError = "";
        ondraftsaved?.();
        return true;
      } catch (err) {
        const message = errorMessage(err);
        if (message === NO_DRAFTS) noDrafts = true;
        // O backend manda o texto em português (é a chave da comparação).
        draftError = t("Rascunho não salvo: {erro}", { erro: message === NO_DRAFTS ? t(NO_DRAFTS) : message });
        return false;
      } finally {
        saving = null;
      }
    })();
    return saving;
  }

  // Salva sozinho 10 s depois da última mudança. Depois de um erro, só
  // tenta de novo quando o texto mudar outra vez.
  $effect(() => {
    if (!sameAccount || !dirty || !hasContent || sending || noDrafts) return;
    contentKey();
    const timer = setTimeout(() => {
      if (!finished && !draftError && !closing) void saveDraft();
    }, AUTOSAVE_MS);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    contentKey();
    draftError = "";
  });

  // Saiu da tela sem fechar (outra mensagem, outra conta): salva o que
  // faltava sem esperar.
  // Na fila dos outros salvamentos (a versão mais nova fica por último) e
  // nunca durante um envio (ele apaga o rascunho).
  $effect(() => () => {
    if (!sameAccount || finished || sending || noDrafts || contentKey() === savedKey || !hasContent) return;
    // O texto é o de agora; o token e o rascunho a trocar são lidos só
    // depois do salvamento em curso (o primeiro salvamento cria o token:
    // sem esperar por ele, este criaria um segundo rascunho).
    const key = contentKey();
    const draft = draftOf();
    void (saving ?? Promise.resolve(true))
      .then(() => {
        // O efeito já foi desmontado. O backend reconfere a identidade e
        // o modo no momento da gravação.
        if (windowLocked() || savedKey === key) return;
        return api.mailSaveDraft(accountId, { ...draft, draftToken: token, replaces });
      })
      .catch(() => {});
  });

  /** Espera as leituras de arquivos (também as que começarem durante a
   * espera). Devolve o erro de alguma delas, se falhou. */
  async function settleReading(): Promise<string | null> {
    let failed: string | null = null;
    while (reading.size) {
      for (const r of await Promise.allSettled([...reading])) {
        if (r.status === "fulfilled" && r.value) failed ??= r.value;
      }
    }
    return failed;
  }

  /** Fechar: salva antes (se mudou, inclusive com um salvamento já em
   * curso) e só fecha com a versão atual no servidor; com erro, o editor
   * fica aberto. */
  async function close() {
    if (!sameAccount || sending || closing) return;
    const ticket = actionGeneration;
    // Já fechando (também enquanto um anexo é lido): um segundo Fechar ou
    // um Enviar no meio não corre junto.
    closing = true;
    try {
      await settleReading();
      if (!currentAction(ticket)) return;
      if (dirty && hasContent) {
        // Digitou enquanto salvava: salva de novo (poucas voltas bastam).
        for (let i = 0; i < 5 && contentKey() !== savedKey; i++) {
          if (!(await saveDraft()) || !currentAction(ticket)) return;
        }
        if (contentKey() !== savedKey) return;
      }
      finished = true;
      onclose();
    } finally {
      closing = false;
    }
  }
  let closing = $state(false);

  /** Fechar pedido de fora (barra da janela do editor, spec 38 R6):
   * `false` se não fechou (erro ao salvar, ou já fechando). */
  export async function requestClose(): Promise<boolean> {
    await close();
    return finished;
  }

  $effect(() => {
    onmeta?.({ subject, token, dirty: dirty && hasContent });
  });

  /** O editor como está agora, para continuar em outro lugar. */
  function currentStart(): ComposeStart {
    return {
      owner,
      to,
      cc,
      bcc,
      subject,
      body,
      bodyHtml: rich ? bodyHtml : null,
      inReplyTo: start.inReplyTo ?? null,
      references: start.references ?? [],
      replyFolder: start.replyFolder ?? null,
      replyUid: start.replyUid ?? null,
      replyValidity: start.replyValidity ?? null,
      attachments: files.map(({ name, mime, data }) => ({ name, mime, data })),
      unavailable,
      // Sempre o token daqui: um salvamento que falhou depois de gravar
      // no servidor não vira um segundo rascunho na janela.
      draftToken: token,
      replaces,
      unsaved: contentKey() !== savedKey,
      receipt,
      delivery,
    };
  }

  /** Passa o editor para uma janela própria (spec 38, R5): espera leituras
   * de arquivos e o salvamento em curso (o token tem de ser o do servidor)
   * e só então entrega; daqui não salva mais. */
  async function popOut() {
    if (!onpopout || sending || closing || !sameAccount) return;
    const ticket = actionGeneration;
    closing = true;
    popping = true;
    try {
      const failed = await settleReading();
      if (failed) {
        error = failed;
        return;
      }
      if (saving) await saving;
      if (!currentAction(ticket)) return;
      const next = currentStart();
      finished = true;
      if (!(await onpopout(next))) finished = false;
    } finally {
      closing = false;
      popping = false;
    }
  }
  /** Passando para a janela: nada digitado agora se perderia. */
  let popping = $state(false);

  /** Descartar: fecha e apaga o rascunho salvo. */
  async function discard() {
    if (!sameAccount) return;
    if (sending || closing) return;
    closing = true;
    // Nenhum salvamento depois deste ponto (recriaria o rascunho).
    finished = true;
    const ticket = actionGeneration;
    await saving?.catch(() => {});
    try {
      if (!currentAction(ticket)) {
        finished = false;
        return;
      }
      if (onServer || replaces) await api.mailDiscardDraft(owner, token, replaces);
      ondraftsaved?.();
      onclose();
    } catch (err) {
      finished = false;
      draftError = t("Não deu para apagar o rascunho: {erro}", { erro: errorMessage(err) });
    } finally {
      closing = false;
    }
  }

  $effect(() => {
    // Resposta: começa no texto; mensagem nova, no destinatário.
    if (start.to) bodyField?.focus(true);
    else toField?.focus();
  });

  function size(n: number) {
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
    return `${(n / 1024 / 1024).toFixed(1)} MB`;
  }

  function readFile(file: File): Promise<string> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const url = String(reader.result);
        resolve(url.slice(url.indexOf(",") + 1));
      };
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
  }

  /** Leituras de arquivos ainda em curso: o envio (e o fechamento)
   * esperam por elas, e o tamanho delas já conta no limite. */
  let reading = $state(new Set<Promise<string | null>>());
  let pendingBytes = $state(0);

  // "Do Nextcloud" (spec 51, R23): anexar uma cópia ou inserir um link.
  let hasCloud = $state(false);
  let cloudPicking = $state(false);
  let cloudChoice = $state<{ id: string; entry: CloudEntry } | null>(null);
  let cloudLink = $state<{ id: string; entry: CloudEntry } | null>(null);
  void api
    .cloudAccounts()
    .then((list) => (hasCloud = list.some((a) => a.connected)))
    .catch(() => {});

  let cloudButton = $state<HTMLButtonElement>();
  /** Diálogo fechado: o foco volta ao "Do Nextcloud" (o `Modal` não devolve). */
  function cloudRefocus() {
    void tick().then(() => cloudButton?.focus());
  }

  function cloudPicked(id: string, entry: CloudEntry) {
    cloudPicking = false;
    // Pasta: só por link.
    if (entry.dir) cloudLink = { id, entry };
    else cloudChoice = { id, entry };
  }

  function attachCloud(id: string, entry: CloudEntry) {
    error = "";
    const job = (async (): Promise<string | null> => {
      const room = MAX_TOTAL - total - pendingBytes;
      if (entry.size > room) {
        error = t("Os anexos passam de 25 MB.");
        return error;
      }
      pendingBytes += entry.size;
      try {
        const a = await api.cloudAttach(id, entry.path, room);
        files = [...files, { ...a, size: base64Size(a.data) }];
        return null;
      } catch (err) {
        const message = errorMessage(err);
        error = message;
        return message;
      } finally {
        pendingBytes -= entry.size;
      }
    })();
    reading = new Set(reading).add(job);
    void job.finally(() => {
      const next = new Set(reading);
      next.delete(job);
      reading = next;
    });
  }

  function addFiles(list: FileList | null) {
    if (!list) return;
    error = "";
    const chosen = Array.from(list);
    if (picker) picker.value = "";
    // Cada leitura devolve o próprio erro: o envio que esperou por ela o
    // vê mesmo que `error` tenha sido limpo ou trocado no meio.
    const job = (async (): Promise<string | null> => {
      let failed: string | null = null;
      for (const file of chosen) {
        if (total + pendingBytes + file.size > MAX_TOTAL) {
          failed ??= t("Os anexos passam de 25 MB.");
          error = failed;
          break;
        }
        pendingBytes += file.size;
        try {
          const data = await readFile(file);
          files = [...files, { name: file.name, mime: file.type || "application/octet-stream", size: file.size, data }];
        } catch {
          const message = t("Não deu para ler {nome}.", { nome: file.name });
          failed ??= message;
          error = message;
        } finally {
          pendingBytes -= file.size;
        }
      }
      return failed;
    })();
    reading = new Set(reading).add(job);
    void job.finally(() => {
      const next = new Set(reading);
      next.delete(job);
      reading = next;
    });
  }

  function canSubmit(ticket: number, failed?: string | null): boolean {
    if (currentAction(ticket) && !failed) return true;
    sending = false;
    error = failed || t("A ação foi interrompida. Revise o e-mail antes de enviar ou agendar de novo.");
    return false;
  }

  async function send(e?: SubmitEvent, confirmed?:string) {
    e?.preventDefault();
    if (sending || closing || empty || !sameAccount) return;
    sending = true;
    error = "";
    // Arquivo escolhido ainda sendo lido: o envio espera por ele (senão
    // sairia sem o anexo). Algum não pôde ser lido (também um que falhou
    // antes do clique, numa leitura ainda em curso): a pessoa decide antes
    // de enviar sem ele.
    const ticket = actionGeneration;
    const failed = await settleReading();
    if (!canSubmit(ticket, failed)) return;
    // Um salvamento em curso termina antes: o envio apaga o rascunho, e um
    // salvamento atrasado o recriaria.
    await saving?.catch(() => {});
    if (!canSubmit(ticket)) return;
    if (!checkAttachment(null,confirmed)) return;
    const draft = draftOf();
    try {
      if (undoSecs > 0) {
        const holdId = await queueSend(accountId, draft, () => canSubmit(ticket));
        if (holdId === null) return;
        finished = true;
        onsent(true, holdId);
      } else {
        await api.mailSend(accountId, draft);
        finished = true;
        onsent(false);
      }
    } catch (err) {
      error = errorMessage(err);
    } finally {
      sending = false;
    }
  }

  // ---- Envio agendado (spec 41)

  let scheduling = $state(false);
  let schedDate = $state("");
  let schedTime = $state("");
  let schedError = $state("");
  const shortcuts = $derived(scheduling ? scheduleTimes(new Date()) : []);

  function openSchedule() {
    const next = scheduleTimes(new Date())[0];
    const d = new Date(next.at * 1000);
    schedDate = dateKey(d);
    schedTime = toTimeInput(next.at);
    schedError = "";
    scheduling = !scheduling;
  }

  /** Confere e guarda na fila local; o editor fecha (R3). Sem a espera para
   * desfazer (R4). */
  async function schedule(at: number | null, confirmed?:string) {
    if (sending || closing || empty || !sameAccount || at === null) {
      if (at === null) schedError = t("Escolha a data e a hora.");
      return;
    }
    const bad = badTime(at, Math.floor(Date.now() / 1000));
    if (bad) {
      schedError = t(bad);
      return;
    }
    sending = true;
    schedError = "";
    error = "";
    const ticket = actionGeneration;
    const failed = await settleReading();
    if (!canSubmit(ticket, failed)) return;
    await saving?.catch(() => {});
    if (!canSubmit(ticket)) return;
    if (!checkAttachment(at,confirmed)) return;
    try {
      await api.mailSchedule(accountId, draftOf(), at);
      finished = true;
      scheduling = false;
      onscheduled?.(at);
    } catch (err) {
      schedError = errorMessage(err);
    } finally {
      sending = false;
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" && scheduling) {
      e.stopPropagation();
      scheduling = false;
      return;
    }
    if (e.key === "Escape" && !sending) {
      e.stopPropagation();
      void close();
    }
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      (e.currentTarget as HTMLFormElement).requestSubmit();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="composer" onsubmit={send} onkeydown={keydown} aria-label={t("Escrever e-mail")} inert={popping}>
  <header>
    <div class="sender">
      <h2>{start.inReplyTo ? t("Responder") : t("Nova mensagem")}</h2>
      <span class="from">{t("De {conta}", { conta: owner.mail?.[0] ?? "" })}</span>
    </div>
    <button type="button" class="icon-btn" disabled={sending || closing}
      aria-label={t("Modelos de e-mail")} title={t("Modelos de e-mail")}
      onclick={() => templateOwner = fingerprint(service)}><Files size={16}/></button>
    {#if onpopout}
      <button
        type="button"
        class="icon-btn ghost"
        onclick={popOut}
        aria-label={t("Abrir em janela separada")}
        title={t("Abrir em janela separada")}
        disabled={sending || closing}
      >
        <ExternalLink size={16} />
      </button>
    {/if}
    <button
      type="button"
      class="icon-btn ghost"
      onclick={close}
      aria-label={t("Fechar")}
      title={t("Fechar e guardar nos Rascunhos (Esc)")}
      disabled={sending || closing}
    >
      {#if closing}<LoaderCircle size={18} class="spin" />{:else}<X size={18} />{/if}
    </button>
  </header>
  {#if notice}<p class="notice" role="status">{notice}</p>{/if}
  <div class="fields">
    <label class="row">
      <span>{t("Para")}</span>
      <AddressInput bind:field={toField} bind:value={to} {accountId} label={t("Para")} placeholder={t("nome@exemplo.com")} />
      {#if !showCc}
        <button type="button" class="link-btn" onclick={() => (showCc = true)}>{t("Cc/Cco")}</button>
      {/if}
    </label>
    {#if showCc}
      <label class="row"><span>Cc</span><AddressInput bind:value={cc} {accountId} label="Cc" /></label>
      <label class="row"><span>{t("Cco")}</span><AddressInput bind:value={bcc} {accountId} label={t("Cco")} /></label>
    {/if}
    <label class="row"><span>{t("Assunto")}</span><input bind:value={subject} /></label>
  </div>
  <MailEditor
    bind:this={bodyField}
    bind:text={body}
    bind:html={bodyHtml}
    bind:rich
    initialText={start.body ?? ""}
    initialHtml={start.bodyHtml ?? null}
    signature={service.mail?.signature ?? ""}
    label={t("Texto do e-mail")}
  />
  {#if service.signatureRich && service.mail?.signature}
    {#if richIntact && sigDoc}
      <iframe
        class="sig-preview"
        tabindex="-1"
        title={t("Assinatura")}
        sandbox="allow-same-origin"
        srcdoc={sigDoc}
        style:height={sigHeight ? `${sigHeight}px` : undefined}
        onload={sigLoaded}
      ></iframe>
    {/if}
    <p class="rich-note">
      {#if richIntact}{t("A assinatura sai com a formatação (logo, cores e links).")}{:else}{t("A assinatura foi mudada ou apagada: o e-mail sai só em texto.")}{/if}
    </p>
  {/if}
  {#if files.length || unavailable.length}
    <ul class="files">
      {#each files as file, i (i)}
        <li>
          <Paperclip size={13} />
          <span class="name">{file.name}</span>
          <span class="size">{size(file.size)}</span>
          <button type="button" class="icon-btn ghost" aria-label={t("Tirar {nome}", { nome: file.name })} onclick={() => (files = files.filter((_, j) => j !== i))}>
            <X size={14} />
          </button>
        </li>
      {/each}
      {#each unavailable as file, i (i)}
        <li class="missing" title={file.reason}>
          <CircleAlert size={13} />
          <span class="name">{file.name}</span>
          <span class="reason">{t("Indisponível: {razao}", { razao: file.reason })}</span>
          <button
            type="button"
            class="icon-btn ghost"
            aria-label={t("Tirar {nome}", { nome: file.name })}
            onclick={() => (unavailable = unavailable.filter((_, j) => j !== i))}
          >
            <X size={14} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  {#if reading.size}<p class="reading" role="status"><LoaderCircle size={13} class="spin" /> {t("Lendo anexos…")}</p>{/if}
  {#if !sameAccount}<p class="error" role="alert">{t("A conta original mudou ou saiu deste modo. O envio e o salvamento estão bloqueados.")}</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if draftError}<p class="error" role="alert">{draftError}</p>{/if}
  {#if scheduling}
    <div class="schedule" role="group" aria-label={t("Agendar envio")}>
      <div class="sched-quick">
        {#each shortcuts as q (q.at)}
          <button type="button" class="chip" disabled={sending || empty} onclick={() => schedule(q.at)}>{t(q.label)}</button>
        {/each}
      </div>
      <div class="sched-custom">
        <input type="date" bind:value={schedDate} aria-label={t("Data do envio")} />
        <input type="time" bind:value={schedTime} aria-label={t("Hora do envio")} />
        <button type="button" class="btn btn-primary" disabled={sending || empty} onclick={() => schedule(fromInputs(schedDate, schedTime))}>
          <CalendarClock size={15} /> {t("Agendar")}
        </button>
      </div>
      <p class="sched-note">{t("O Papeo precisa estar aberto na hora. Se estiver fechado, o e-mail sai ao abrir (até 30 min de atraso) ou espera você decidir.")}</p>
      {#if schedError}<p class="error" role="alert">{schedError}</p>{/if}
    </div>
  {/if}
  {#if delivery}
    <p class="delivery-note">{t("A confirmação de entrega depende dos servidores e pode nunca chegar. A falta dela não quer dizer que o e-mail não chegou.")}</p>
  {/if}
  <footer>
    <button type="submit" class="btn btn-primary" disabled={sending || empty || !sameAccount}
      title={t("De {conta}",{conta:owner.mail?.[0] ?? ""})}>
      {#if sending}<LoaderCircle size={15} class="spin" /> {t("Enviando…")}{:else}<Send size={15} /> {t("Enviar")}{/if}
    </button>
    <span class="sending-as" title={owner.mail?.[0]}>{owner.mail?.[0]}</span>
    {#if onscheduled}
      <button
        type="button"
        class="btn"
        class:active={scheduling}
        onclick={openSchedule}
        disabled={sending || empty || !sameAccount}
        aria-expanded={scheduling}
        title={t("Agendar envio")}
      >
        <CalendarClock size={15} /> {t("Agendar envio")}
      </button>
    {/if}
    <button type="button" class="btn" onclick={() => picker?.click()} disabled={sending}>
      <Paperclip size={15} /> {t("Anexar")}
    </button>
    <input bind:this={picker} type="file" multiple hidden onchange={(e) => addFiles(e.currentTarget.files)} />
    <button
      type="button"
      class="btn"
      class:active={receipt}
      onclick={() => (receipt = !receipt)}
      disabled={sending}
      aria-pressed={receipt}
      title={t("Pedir confirmação de leitura: quem receber decide se confirma que abriu o e-mail.")}
    >
      <MailCheck size={15} /> {t("Confirmação de leitura")}
    </button>
    <button
      type="button"
      class="btn"
      class:active={delivery}
      onclick={() => (delivery = !delivery)}
      disabled={sending}
      aria-pressed={delivery}
      title={t("Pedir confirmação de entrega: o servidor avisa quando o e-mail chega à caixa de quem recebe. Depende dos servidores e pode nunca chegar.")}
    >
      <PackageCheck size={15} /> {t("Confirmação de entrega")}
    </button>
    {#if hasCloud}
      <button type="button" class="btn" bind:this={cloudButton} onclick={() => (cloudPicking = true)} disabled={sending}>
        <Cloud size={15} /> {t("Do Nextcloud")}
      </button>
    {/if}
    <button type="button" class="btn ghost-danger" onclick={discard} disabled={sending || closing}>
      <Trash2 size={15} /> {t("Descartar")}
    </button>
    <span class="hint">
      {#if savedAt && !dirty}{t("Rascunho salvo às {hora}", { hora: savedAt.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }) })} ·
      {/if}{t("{tecla} Enter envia", { tecla: navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl" })}
    </span>
  </footer>
</form>

{#if cloudPicking}
  <CloudPicker
    title={t("Anexar do Nextcloud")}
    onpick={cloudPicked}
    onclose={() => {
      cloudPicking = false;
      cloudRefocus();
    }}
    onnotice={(text) => (error = text)}
  />
{/if}

{#if cloudChoice}
  {@const c = cloudChoice}
  <ConfirmDialog
    title={c.entry.name}
    message={t("Anexar uma cópia ao e-mail ou inserir um link para o arquivo no Nextcloud?")}
    confirmLabel={t("Anexar uma cópia")}
    cancelLabel={t("Inserir um link")}
    danger={false}
    onclose={() => {
      cloudChoice = null;
      cloudRefocus();
    }}
    oncancel={() => {
      // `c` acompanha `cloudChoice`: lido antes de limpar.
      const picked = c;
      cloudChoice = null;
      cloudLink = picked;
    }}
    onconfirm={() => {
      const picked = c;
      cloudChoice = null;
      cloudRefocus();
      attachCloud(picked.id, picked.entry);
    }}
  />
{/if}

{#if cloudLink}
  {@const c = cloudLink}
  <CloudShareDialog
    id={c.id}
    entry={c.entry}
    onclose={() => {
      cloudLink = null;
      // Ao inserir, o editor pega o foco logo depois.
      cloudRefocus();
    }}
    onnotice={(text) => (error = text)}
    oninsert={(url) => bodyField?.insertLink(url)}
  />
{/if}

{#if templateOwner && templateOwner === fingerprint(service) && sameAccount}
  <templates.component {service} onclose={() => templateOwner = ""}
    oninsert={(next,text) => {
      templateOwner = "";
      if (!subject.trim() && !start.inReplyTo) subject = next;
      void tick().then(() => bodyField?.insertTemplate(text));
    }}/>
{/if}

{#if attachmentAsk && sameAccount}
  {@const pending = attachmentAsk}
  <ConfirmDialog title={t("Faltou o anexo?")}
    message={t("O texto menciona um anexo, mas nenhum arquivo foi adicionado. Remetente: {conta}.",{conta:service.mail?.user ?? ""})}
    confirmLabel={pending.at == null ? t("Enviar sem anexo") : t("Agendar sem anexo")}
    cancelLabel={t("Voltar ao e-mail")} danger={false}
    onclose={() => attachmentAsk = null}
    onconfirm={() => {
      attachmentAsk = null;
      if (pending.key !== confirmationKey()) return;
      if (pending.at != null) void schedule(pending.at,pending.key);
      else void send(undefined,pending.key);
    }}/>
{/if}

<style>
  .sending-as {
    font-size: 12px;
    color: var(--text-muted);
    max-width: min(24rem, 100%);
    overflow-wrap: anywhere;
  }
  .sig-preview {
    /* Só para ver: links da assinatura não navegam aqui dentro. */
    pointer-events: none;
    display: block;
    width: calc(100% - 32px);
    height: 60px;
    margin: 6px 16px 0;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: #fff;
    flex-shrink: 0;
  }
  .reading {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 4px 16px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .rich-note {
    margin: 0;
    padding: 4px 16px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .composer {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    overflow: auto;
    background: var(--bg);
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding: 12px 16px 8px;
  }
  h2 {
    font-size: 15px;
    margin: 0;
  }
  .sender {
    display: flex;
    flex: 1 1 140px;
    min-width: 0;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 10px;
    overflow-wrap: anywhere;
  }
  .from {
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .fields {
    border-top: 1px solid var(--border);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 16px;
    border-bottom: 1px solid var(--border);
  }
  .row span {
    width: 58px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .row input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    padding: 9px 0;
    font: inherit;
    outline: none;
  }
  .files {
    list-style: none;
    margin: 0;
    padding: 6px 16px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    border-top: 1px solid var(--border);
  }
  .files li {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 4px 2px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-size: 12.5px;
    max-width: 260px;
  }
  .files .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .files .size {
    color: var(--text-faint);
  }
  /* Anexo da original que não veio (spec 42, R28): à vista, sem ir. */
  .files li.missing {
    max-width: 100%;
    border-style: dashed;
    color: var(--warn-text);
  }
  .files li.missing {
    flex-wrap: wrap;
  }
  .files li.missing .name {
    flex: 1;
    min-width: 0;
  }
  .files .reason {
    order: 1;
    flex-basis: 100%;
    padding: 0 4px 4px 19px;
    color: var(--text-muted);
  }
  .error {
    margin: 0;
    padding: 8px 16px;
    color: var(--danger);
    font-size: 13px;
  }
  .ghost-danger {
    color: var(--danger);
  }
  .notice {
    margin: 0;
    padding: 8px 16px;
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-size: 13px;
  }
  /* Envio agendado (spec 41). */
  .schedule {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 16px;
    border-top: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  .sched-quick,
  .sched-custom {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .sched-quick .chip {
    padding: 4px 12px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
  }
  .sched-quick .chip:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .sched-custom input {
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .sched-note {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  footer .btn.active {
    background: var(--bg-hover);
  }
  /* O aviso da confirmação de entrega (spec 61, R6), enquanto ligada. */
  .delivery-note {
    margin: 0;
    padding: 6px 16px 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  /* Opção ligada (confirmação de leitura ou de entrega): fica à vista até
     o envio. */
  footer .btn[aria-pressed="true"] {
    border-color: var(--accent);
    color: var(--accent);
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 10px 16px;
    border-top: 1px solid var(--border);
  }
  /* Sem espaço ao lado dos botões (painel estreito, tela dividida), a dica
     desce para a linha de baixo em vez de sair cortada pela borda. */
  .hint {
    margin-left: auto;
    color: var(--text-faint);
    font-size: 12px;
    white-space: nowrap;
  }
  .composer :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .composer :global(.spin) {
      animation: none;
    }
  }
</style>
