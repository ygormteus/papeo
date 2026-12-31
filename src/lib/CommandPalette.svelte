<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { fingerprint } from "./communication/records";
  import { sheetError } from "./sheet/errors";
  import { mergeWithPasswords } from "./pdfMerge";
  import { t, tk } from "./i18n.svelte";
  import { Activity, ChevronDown, CirclePlus, FilePen, FileSpreadsheet, FileStack, FileText, FolderOpen, House, Info, Keyboard, ListTodo, Mail, MessageCircle, MessagesSquare, NotebookPen, Search, Settings, SquareCheck } from "@lucide/svelte";
  import Modal from "./Modal.svelte";
  import ServiceAvatar from "./ServiceAvatar.svelte";
  import {
    api,
    searchable,
    sheetApi,
    type Contact,
    type Organizer,
    type RecentChat,
    type RecentDoc,
    type ServiceView,
    type TalkRoom,
  } from "./api";
  import { contactLabel, contactOf, whenLabel } from "./tasks";
  import { TAB_LABEL, searchSettings, type SettingsTarget } from "./settingsIndex";
  import {
    SERVER_DELAY_MS,
    clipQuery,
    docMatches,
    limitGroup,
    mailFromCache,
    prepareMail,
    mergeMail,
    talkMatches,
    taskQueue,
    wantsServer,
    type MailHit,
  } from "./globalSearch";

  let {
    services,
    recent,
    onclose,
    onselect,
    onadd,
    onchat,
    onerror,
    org,
    ontasks,
    oncontact,
    onsetting,
    ondiagnostic,
    onshortcuts,
    onmail,
    onhub,
    everything = false,
  }: {
    services: ServiceView[];
    recent: RecentChat[];
    org: Organizer;
    ontasks: () => void;
    /** Abre as Configurações na aba e na opção indicadas. */
    onsetting: (target?: SettingsTarget) => void;
    /** Abre a pré-visualização do diagnóstico (spec 48). */
    ondiagnostic: () => void;
    /** Lista de atalhos (spec 75). */
    onshortcuts: () => void;
    /** Abre o leitor da conta numa mensagem achada (spec 47 R13). */
    onmail: (hit: MailHit, s: ServiceView) => void;
    onhub: (first: "mail" | "pending") => void;
    /** Abre a conversa do contato com o painel. */
    oncontact: (contact: Contact) => void;
    onclose: () => void;
    onselect: (id: string | null) => void;
    onadd: () => void;
    /** Abre o serviço e procura a conversa pelo nome. */
    onchat: (serviceId: string, query: string, exact: boolean) => void;
    /** Motivo de uma abertura que falhou (a paleta já fechou). */
    onerror: (message: string) => void;
    /** Busca global (Ctrl/Cmd+Shift+F, spec 47): e-mail, Talk, documentos,
     *  tarefas e anotações primeiro. */
    everything?: boolean;
  } = $props();

  type Kind =
    | "service" | "chat" | "search" | "home" | "add" | "task" | "note" | "tasks" | "setting" | "sheet" | "writer"
    | "open-sheet" | "open-pdf" | "merge-pdf" | "diagnostic" | "keys" | "mail" | "talk" | "doc" | "more" | "info";
  type Entry = {
    key: string;
    kind: Kind;
    group: string;
    label: string;
    detail?: string;
    service?: ServiceView;
    /** Linha de aviso (erro ou andamento de um grupo): não é escolhível. */
    info?: boolean;
    run: () => void;
  };

  let query = $state("");
  let index = $state(0);
  /** Grupos abertos por "ver mais" (R3). */
  let expanded = $state<Record<string, boolean>>({});

  const normalize = (s: string) =>
    s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
  const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

  // Fontes da busca global (spec 47). Tudo fica só na memória desta janela
  // e some ao fechar (R17); nada é buscado nas páginas dos sites (R7).
  const mailAccounts = $derived(services.filter((s) => s.inMode && s.mail && s.reader));
  const talkAccounts = $derived(services.filter((s) => s.inMode && s.kind === "nextcloud"));
  const talkReady = (s: ServiceView) => s.reader && s.mailStatus?.state === "ok";
  let caches = $state.raw<Record<string, ReturnType<typeof prepareMail>>>({});
  const scope = $derived(JSON.stringify(mailAccounts.map((s) =>
    [s.id, s.session, s.mail?.host, s.mail?.port, s.mail?.user])));
  let docs = $state<RecentDoc[] | null>(null);
  let docsFailed = $state(false);
  let rooms = $state<Record<string, TalkRoom[] | "error">>({});
  /** Resultado do servidor por conta, da busca atual. */
  let server = $state<Record<string, MailHit[]>>({});
  /** Situação da busca no servidor por conta: `pending`, `error` ou o `state` do backend. */
  let serverState = $state<Record<string, string>>({});

  const queue = taskQueue();
  /** Geração da busca no servidor: resposta de uma busca antiga é ignorada (R10). */
  let generation = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    void scope;
    let active = true;
    const cancel: (() => void)[] = [];
    caches = {};
    // Cada conta fica pesquisável assim que chega. O trabalho de preparar
    // campos para as próximas teclas sai do caminho da abertura da paleta.
    for (const s of untrack(() => mailAccounts)) {
      api.mailCached(s).then(
        (c) => {
          if (!active) return;
          const id = s.id;
          caches = { ...caches, [id]: (q: string) => mailFromCache(id, c, q) };
          const prepare = () => {
            if (active) caches = { ...caches, [id]: prepareMail(id, c) };
          };
          if (typeof requestIdleCallback === "function") {
            const job = requestIdleCallback(prepare, { timeout: 1500 });
            cancel.push(() => cancelIdleCallback(job));
          } else {
            const job = setTimeout(prepare, 40 + cancel.length * 20);
            cancel.push(() => clearTimeout(job));
          }
        },
        () => {},
      );
    }
    return () => {
      active = false;
      for (const stop of cancel) stop();
    };
  });

  // Uma vez por sessão ativa. Uma resposta anterior não substitui as
  // salas do novo login, mesmo se o nome e o id da conta forem iguais.
  const roomScope = $derived(JSON.stringify(talkAccounts.filter(talkReady).map((s) =>
    [fingerprint(s), s.talkGeneration])));
  $effect(() => {
    void roomScope;
    let current = true;
    rooms = {};
    for (const s of untrack(() => talkAccounts.filter(talkReady))) {
      api.talkRooms(s, true).then(
        (r) => { if (current) rooms[s.id] = r; },
        () => { if (current) rooms[s.id] = "error"; },
      );
    }
    return () => { current = false; };
  });

  onMount(() => {
    api.recentDocs().then((d) => (docs = d), () => (docsFailed = true));
    return () => {
      stopServer();
      clearTimeout(timer);
    };
  });

  let ticket: number | undefined;
  function stopServer() {
    generation++;
    queue.cancel();
    if (ticket !== undefined) void api.mailSearchSession(ticket).catch(() => {});
    ticket = undefined;
  }

  async function searchServer(raw: string) {
    const mine = generation;
    const accounts = mailAccounts;
    if (!accounts.length || !wantsServer(raw)) return;
    const q = clipQuery(raw);
    for (const s of accounts) serverState[s.id] = "pending";
    let started: number;
    try {
      started = await api.mailSearchSession();
    } catch {
      if (mine === generation) for (const s of accounts) serverState[s.id] = "error";
      return;
    }
    if (mine !== generation) {
      void api.mailSearchSession(started).catch(() => {});
      return;
    }
    ticket = started;
    for (const s of accounts) {
      queue.push(() =>
        api.mailSearchGlobal(s, q, started).then(
          (r) => {
            if (mine !== generation) return;
            serverState[s.id] = r.state;
            server[s.id] = r.hits.map((h) => ({ serviceId: s.id, folder: h.folder, validity: h.validity, message: h.message, source: "server" as const }));
          },
          () => {
            if (mine === generation) serverState[s.id] = "error";
          },
        ),
      );
    }
  }

  // A cada tecla: a busca anterior no servidor deixa de valer; a nova sai
  // depois de 400 ms sem digitar, com 3 letras ou mais (R9, R10).
  $effect(() => {
    const raw = query;
    void scope;
    untrack(() => {
      clearTimeout(timer);
      timer = undefined;
      stopServer();
      server = {};
      serverState = {};
      expanded = {};
      if (wantsServer(raw)) {
        timer = setTimeout(() => {
          timer = undefined;
          void searchServer(raw);
        }, SERVER_DELAY_MS);
      }
    });
  });

  /** Linhas de um grupo: até 5 e "ver mais" (R3). */
  function limited(group: string, items: Entry[]): Entry[] {
    const { shown, more } = limitGroup(items, !!expanded[group]);
    if (!more) return shown;
    return [
      ...shown,
      {
        key: `more-${group}`,
        kind: "more",
        group,
        label: t("Ver mais ({n})", { n: more }),
        run: () => {
          expanded[group] = true;
        },
      },
    ];
  }

  const info = (group: string, key: string, label: string): Entry => ({
    key: `info-${key}`,
    kind: "info",
    group,
    label,
    info: true,
    run: () => {},
  });


  function openDoc(d: RecentDoc) {
    onclose();
    // Arquivo que sumiu: o mesmo aviso dos recentes (R6).
    if (!d.exists) return onerror(t("Não encontrado: {pasta}", { pasta: d.dir }));
    const opener = d.kind === "pdf" ? sheetApi.openPdf : d.kind === "docx" ? sheetApi.openDoc : sheetApi.openSheet;
    opener(d.path).catch((e) => onerror(sheetError(e)));
  }

  const entries = $derived.by<Entry[]>(() => {
    const raw = query.trim();
    const q = normalize(raw);
    const has = (...texts: string[]) => !q || texts.some((x) => normalize(x).includes(q));
    const byId = new Map(services.map((s) => [s.id, s]));

    const accounts: Entry[] = services
      .filter((s) => has(s.name))
      .map((s) => ({
        key: `svc-${s.id}`,
        kind: "service",
        group: tk("Contas"),
        label: s.name,
        detail: s.unread ? t("{n} não lidas", { n: s.unread }) : s.loaded ? "" : t("dormindo"),
        service: s,
        run: () => onselect(s.id),
      }));

    const chats: Entry[] = recent
      .filter((m) => byId.has(m.serviceId) && has(m.title, m.body))
      .slice(0, 6)
      .map((m, i) => {
        const service = byId.get(m.serviceId)!;
        return {
          key: `chat-${i}`,
          kind: "chat",
          group: tk("Conversas recentes"),
          label: m.title,
          detail: m.body ? `${service.name} · ${clip(m.body, 36)}` : service.name,
          service,
          run: () => onchat(m.serviceId, m.chat, true),
        };
      });

    const searches: Entry[] = raw
      ? services.filter(searchable).map((s) => ({
          key: `search-${s.id}`,
          kind: "search",
          group: tk("Buscar contato ou grupo"),
          label: t("Buscar “{busca}” em {conta}", { busca: clip(raw, 40), conta: s.name }),
          detail: s.loaded ? "" : t("vai acordar"),
          service: s,
          run: () => onchat(s.id, raw, false),
        }))
      : [];

    // E-mail (R8–R11): lista guardada na hora, servidor depois; um aviso por
    // conta que não pôde buscar, sem tirar os resultados das outras (R20).
    const mailGroup = tk("E-mail");
    const mail: Entry[] = [];
    if (raw) {
      const local = mailAccounts.flatMap((s) => caches[s.id]?.(raw) ?? []);
      const remote = Object.values(server).flat();
      const hits = mergeMail(local, remote);
      mail.push(
        ...limited(
          mailGroup,
          hits.map((h) => {
            const service = byId.get(h.serviceId);
            const who = h.message.from.name || h.message.from.email;
            return {
              key: `mail-${h.serviceId}-${h.folder}-${h.message.uid}`,
              kind: "mail" as const,
              group: mailGroup,
              label: h.message.subject || t("(sem assunto)"),
              detail: [service?.name, who].filter(Boolean).join(" · "),
              run: () => { if (service) onmail(h, service); },
            };
          }),
        ),
      );
      for (const s of mailAccounts) {
        const state = serverState[s.id];
        const note =
          state === "busy"
            ? t("{conta}: leitor ocupado, a busca pode estar incompleta", { conta: s.name })
            : state === "offline" || state === "connecting"
            ? t("{conta}: sem conexão", { conta: s.name })
            : state === "auth"
              ? t("{conta}: senha recusada", { conta: s.name })
              : state === "noPassword"
                ? t("{conta}: falta a senha neste computador", { conta: s.name })
                : state === "error"
                  ? t("{conta}: a busca no servidor falhou", { conta: s.name })
                  : null;
        if (note) mail.push(info(mailGroup, `mail-${s.id}`, note));
      }
      if (Object.values(serverState).includes("pending")) mail.push(info(mailGroup, "mail-pending", t("Buscando no servidor…")));
    }

    // Talk (R14–R16): salas e última mensagem.
    const talkGroup = tk("Talk");
    const talk: Entry[] = [];
    if (raw) {
      const found = talkAccounts.flatMap((s) => {
        const list = rooms[s.id];
        return Array.isArray(list) ? talkMatches(list, raw).map((r) => ({ s, r })) : [];
      });
      talk.push(
        ...limited(
          talkGroup,
          found.map(({ s, r }) => ({
            key: `talk-${s.id}-${r.token}`,
            kind: "talk" as const,
            group: talkGroup,
            label: r.name,
            detail: [s.name, r.last ? clip(r.last.text, 36) : ""].filter(Boolean).join(" · "),
            // Mesmo caminho do aviso (`papeo://talk-reveal`, R15).
            run: () => onchat(s.id, `talk:${r.token}`, false),
          })),
        ),
      );
      for (const s of talkAccounts) {
        const note = !s.reader
          ? t("{conta}: o leitor do Talk está desligado", { conta: s.name })
          : !talkReady(s)
            ? t("{conta}: sem conexão", { conta: s.name })
            : rooms[s.id] === "error"
              ? t("{conta}: não deu para buscar as conversas", { conta: s.name })
              : null;
        if (note) talk.push(info(talkGroup, `talk-${s.id}`, note));
      }
    }

    // Documentos recentes (R6).
    const docsGroup = tk("Documentos");
    const docEntries: Entry[] = [];
    if (raw) {
      docEntries.push(
        ...limited(
          docsGroup,
          docMatches(docs ?? [], raw).map((d) => ({
            key: `doc-${d.path}`,
            kind: "doc" as const,
            group: docsGroup,
            label: d.name,
            detail: d.exists ? d.dir : t("Não encontrado: {pasta}", { pasta: d.dir }),
            run: () => openDoc(d),
          })),
        ),
      );
      if (docsFailed) docEntries.push(info(docsGroup, "docs", t("Não deu para ler os documentos recentes.")));
    }

    // Tarefas e anotações (busca no texto; "#cliente" acha anotações
    // marcadas assim).
    const now = new Date();
    const live = (c: Contact) => services.some((s) => s.id === c.serviceId);
    const tasks: Entry[] = raw
      ? limited(
          tk("Tarefas"),
          org.tasks
            .filter((k) => has(k.text))
            .sort((a, b) => Number(a.done) - Number(b.done))
            .map((k) => {
              const c = contactOf(org, k);
              const when = k.done ? t("feita") : whenLabel(k, now);
              const who = c ? contactLabel(c, services.find((s) => s.id === c.serviceId)?.name) : "";
              return {
                key: `task-${k.id}`,
                kind: "task" as const,
                group: tk("Tarefas"),
                label: clip(k.text, 60),
                detail: [when, who].filter(Boolean).join(" · "),
                run: () => (c && live(c) ? oncontact(c) : ontasks()),
              };
            }),
        )
      : [];
    const notes: Entry[] = raw
      ? limited(
          tk("Anotações"),
          org.contacts
            .filter((c) => c.note && has(c.note, c.chat))
            .map((c) => {
              const line = c.note.split("\n").find((l) => normalize(l).includes(q)) ?? c.note.split("\n")[0];
              return {
                key: `note-${c.id}`,
                kind: "note" as const,
                group: tk("Anotações"),
                label: contactLabel(c, services.find((s) => s.id === c.serviceId)?.name),
                detail: clip(line.trim(), 44),
                run: () => (live(c) ? oncontact(c) : ontasks()),
              };
            }),
        )
      : [];

    const settings: Entry[] = searchSettings(raw, 5, t).map((e) => ({
      key: `setting-${e.label}`,
      kind: "setting",
      group: tk("Configurações"),
      label: t(e.label),
      detail: t(TAB_LABEL[e.tab]),
      run: () => onsetting({ tab: e.tab, label: e.label }),
    }));

    const extras: Entry[] = [
      { key: "home", kind: "home", group: "Papeo", label: tk("Início"), run: () => onselect(null) },
      ...(services.some((s) => s.inMode) ? [
        { key: "central", kind: "talk" as const, group: "Papeo", label: tk("Central de comunicação"), run: () => onhub("mail") },
        { key: "pending", kind: "tasks" as const, group: "Papeo", label: tk("Pendências"), run: () => onhub("pending") },
      ] : []),
      ...(mailAccounts.length ? [
        { key: "inbox", kind: "mail" as const, group: "Papeo", label: tk("Caixa unificada"), run: () => onhub("mail") },
      ] : []),
      { key: "tasks", kind: "tasks", group: "Papeo", label: tk("Tarefas"), run: ontasks },
      { key: "add", kind: "add", group: "Papeo", label: tk("Adicionar serviço"), run: onadd },
      { key: "settings", kind: "setting", group: "Papeo", label: tk("Configurações"), run: () => onsetting() },
      { key: "sheet-new", kind: "sheet", group: "Papeo", label: tk("Nova planilha"), run: () => launch(sheetApi.newSheet()) },
      { key: "sheet-open", kind: "open-sheet", group: "Papeo", label: tk("Abrir planilha…"), run: () => launch(sheetApi.openSheet()) },
      { key: "writer-new", kind: "writer", group: "Papeo", label: tk("Novo documento"), run: () => launch(sheetApi.newDoc()) },
      { key: "writer-open", kind: "open-sheet", group: "Papeo", label: tk("Abrir documento…"), run: () => launch(sheetApi.openDoc()) },
      { key: "pdf-open", kind: "open-pdf", group: "Papeo", label: tk("Abrir PDF…"), run: () => launch(sheetApi.openPdf()) },
      { key: "pdf-merge", kind: "merge-pdf", group: "Papeo", label: tk("Juntar PDFs…"), run: () => launch(mergeWithPasswords()) },
      { key: "keys", kind: "keys", group: "Papeo", label: tk("Atalhos do teclado"), run: onshortcuts },
      { key: "diagnostic", kind: "diagnostic", group: "Papeo", label: tk("Copiar diagnóstico"), run: ondiagnostic },
    ];
    // Grupos da busca global na ordem do R3.
    const found = [...mail, ...talk, ...docEntries, ...tasks, ...notes];
    const papeo = extras.filter((e) => has(e.label, t(e.label))).map((e) => ({ ...e, label: t(e.label) }));
    return everything
      ? [...found, ...accounts, ...chats, ...settings, ...searches, ...papeo]
      : [...accounts, ...chats, ...found, ...settings, ...searches, ...papeo];
  });

  $effect(() => {
    query;
    index = 0;
  });

  // O primeiro escolhível (o topo pode ser um aviso).
  $effect(() => {
    if (entries[index]?.info) {
      const first = entries.findIndex((e) => !e.info);
      if (first >= 0) index = first;
    }
  });

  /** Abre a janela do documento e fecha a paleta; o motivo de uma falha vai
   *  para o aviso da janela principal (spec 36 R14). */
  function launch(action: Promise<void>) {
    onclose();
    action.catch((e) => onerror(sheetError(e)));
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const n = entries.length;
      if (!entries.some((x) => !x.info)) return;
      // Percorre os grupos pulando os avisos (R4).
      let i = index;
      do i = (i + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
      while (entries[i].info);
      index = i;
    } else if (e.key === "Enter") {
      e.preventDefault();
      const entry = entries[index];
      if (entry && !entry.info) entry.run();
      else if (timer && wantsServer(query)) {
        // Sem item a abrir: Enter não espera os 400 ms.
        clearTimeout(timer);
        timer = undefined;
        searchServer(query);
      }
    }
  }
</script>

<Modal {onclose} label={everything ? t("Busca global") : t("Buscar")} width={560} top>
  <div class="search">
    <Search size={18} />
    <!-- svelte-ignore a11y_autofocus -->
    <input
      bind:value={query}
      onkeydown={keydown}
      placeholder={everything
        ? t("Buscar em e-mails, Talk, documentos, tarefas e anotações…")
        : t("Conta, contato, tarefa, anotação ou configuração…")}
      aria-label={everything ? t("Busca global") : t("Buscar")}
      maxlength={200}
      autofocus
      autocomplete="off"
      autocorrect="off"
      autocapitalize="off"
      spellcheck="false"
      role="combobox"
      aria-expanded="true"
      aria-controls="palette-list"
      aria-activedescendant={entries[index] && !entries[index].info ? `palette-${index}` : undefined}
    />
  </div>
  <ul id="palette-list" role="listbox" aria-label={t("Resultados")}>
    {#each entries as entry, i (entry.key)}
      {#if i === 0 || entries[i - 1].group !== entry.group}
        <li class="group" role="presentation">{t(entry.group)}</li>
      {/if}
      {#if entry.info}
        <li class="info" role="presentation">
          <span class="glyph"><Info size={16} /></span>
          <span class="label">{entry.label}</span>
        </li>
      {:else}
        <li
          id="palette-{i}"
          role="option"
          aria-selected={i === index}
          class:selected={i === index}
          onclick={entry.run}
          onkeydown={() => {}}
          onmousemove={() => (index = i)}
        >
          {#if entry.kind === "service" && entry.service}
            <ServiceAvatar service={entry.service} size={22} dimmed={!entry.service.loaded} />
          {:else if entry.kind === "chat"}
            <span class="glyph"><MessageCircle size={17} /></span>
          {:else if entry.kind === "search"}
            <span class="glyph"><Search size={17} /></span>
          {:else if entry.kind === "home"}
            <span class="glyph"><House size={17} /></span>
          {:else if entry.kind === "task"}
            <span class="glyph"><SquareCheck size={17} /></span>
          {:else if entry.kind === "note"}
            <span class="glyph"><NotebookPen size={17} /></span>
          {:else if entry.kind === "tasks"}
            <span class="glyph"><ListTodo size={17} /></span>
          {:else if entry.kind === "sheet"}
            <span class="glyph"><FileSpreadsheet size={17} /></span>
          {:else if entry.kind === "writer"}
            <span class="glyph"><FilePen size={17} /></span>
          {:else if entry.kind === "open-sheet"}
            <span class="glyph"><FolderOpen size={17} /></span>
          {:else if entry.kind === "open-pdf" || entry.kind === "doc"}
            <span class="glyph"><FileText size={17} /></span>
          {:else if entry.kind === "merge-pdf"}
            <span class="glyph"><FileStack size={17} /></span>
          {:else if entry.kind === "keys"}
            <Keyboard size={18} />
          {:else if entry.kind === "diagnostic"}
            <span class="glyph"><Activity size={17} /></span>
          {:else if entry.kind === "mail"}
            <span class="glyph"><Mail size={17} /></span>
          {:else if entry.kind === "talk"}
            <span class="glyph"><MessagesSquare size={17} /></span>
          {:else if entry.kind === "more"}
            <span class="glyph"><ChevronDown size={17} /></span>
          {:else if entry.kind === "setting"}
            <span class="glyph"><Settings size={17} /></span>
          {:else}
            <span class="glyph"><CirclePlus size={17} /></span>
          {/if}
          <span class="label">{entry.label}</span>
          {#if entry.detail}<span class="detail">{entry.detail}</span>{/if}
        </li>
      {/if}
    {:else}
      <li class="none" role="presentation">{t("Nada encontrado.")}</li>
    {/each}
  </ul>
  {#if !query.trim() && everything}
    <p class="tip">{t("Procura nas listas guardadas e, com 3 letras ou mais, na Caixa de Entrada e nos Enviados de cada conta de e-mail.")}</p>
  {:else if !query.trim() && services.some(searchable)}
    <p class="tip">{t("Digite um nome para procurar contatos e grupos no WhatsApp ou no Telegram.")}</p>
  {/if}
</Modal>


<style>
  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 16px;
    height: 52px;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
  }

  input {
    flex: 1;
    border: 0;
    outline: none;
    background: transparent;
    font-size: 16px;
    color: var(--text);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 6px;
    max-height: 340px;
    overflow-y: auto;
  }

  li {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 42px;
    padding: 0 10px;
    border-radius: 10px;
    cursor: pointer;
  }

  li.selected {
    background: var(--bg-hover);
  }

  .glyph {
    display: inline-grid;
    place-items: center;
    width: 22px;
    color: var(--text-muted);
  }

  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .group {
    height: auto;
    padding: 10px 10px 4px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-muted);
    cursor: default;
  }

  .tip {
    margin: 0;
    padding: 10px 16px 14px;
    border-top: 1px solid var(--border);
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .detail {
    flex: none;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .none {
    justify-content: center;
    color: var(--text-muted);
    cursor: default;
  }

  .info {
    height: auto;
    min-height: 34px;
    font-size: 13px;
    color: var(--text-muted);
    cursor: default;
  }

  .info .label {
    white-space: normal;
  }
</style>
