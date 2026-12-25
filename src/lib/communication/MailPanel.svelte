<script lang="ts">
  import { onDestroy } from "svelte";
  import {
    Star,
    ListPlus,
    Paperclip,
    MessagesSquare,
    RotateCw,
    SlidersHorizontal,
    X,
    Trash2,
    ArrowDown,
  } from "@lucide/svelte";
  import { api, serviceColor, isStaleMail, type ServiceView, type MailCache, type MailFolder } from "../api";
  import { t } from "../i18n.svelte";
  import { size, when, who } from "../mail/format";
  import { items, createItem } from "./records";
  import { defaults, restoreFilters, selectMail, conversation, mailOrigin, type MailHit } from "./mail";
  import { accountLabel, type Boards, type Change, type OpenMail, type FollowRequest } from "./hub";
  import Rules from "./Rules.svelte";

  let {
    mail,
    connected,
    cache,
    hits,
    boards,
    change,
    follow,
    openMail,
    keep,
    busy,
  }: {
    mail: ServiceView[];
    connected: ServiceView[];
    cache: Record<string, MailCache>;
    hits: MailHit[];
    boards: Boards;
    change: Change;
    follow: FollowRequest;
    openMail: OpenMail;
    keep: (s: ServiceView, next: MailCache) => void;
    busy: boolean;
  } = $props();
  let filters = $state(defaults());
  let account = $state("");
  let advanced = $state(false);
  let error = $state("");
  let searchName = $state("");
  let history = $state("");
  let limit = $state(50);
  let refreshing = $state(false);
  let issues = $state<Record<string, string>>({});
  let progress = $state<Record<string, string>>({});
  let updated = $state<Record<string, number>>({});
  let alive = true;
  onDestroy(() => {
    alive = false;
  });
  const selected = $derived(connected.find((s) => s.id === account));
  const targets = $derived(selected ? [selected] : connected);
  const listed = $derived(hits.filter((h) => !account || h.account.id === account));
  const valid = $derived(
    (!filters.from || !filters.until || filters.from <= filters.until) &&
      (!filters.maxKb || +filters.minKb <= +filters.maxKb) &&
      +filters.minKb >= 0 &&
      +filters.maxKb >= 0,
  );
  const shown = $derived(valid ? selectMail(listed, filters) : []);
  const tags = $derived([...new Set(listed.flatMap((h) => h.tags))].sort());
  const folders = $derived(selected ? (cache[selected.id]?.folders ?? []) : []);
  const saved = $derived(connected.flatMap((s) => items(boards[s.id], "search").map((row) => ({ s, row }))));
  const favorites = $derived(
    connected.flatMap((s) => items(boards[s.id], "folder").map((row) => ({ s, row }))),
  );
  const currentFolder = $derived(
    filters.folder
      ? folders.find((f) =>
          filters.folder.startsWith("/") ? f.path === filters.folder.slice(1) : f.role === filters.folder,
        )
      : undefined,
  );
  const favorite = $derived(
    favorites.find(({ s, row }) => s.id === account && row.data.path === currentFolder?.path)?.row,
  );
  function chooseFolder(s: ServiceView, path: string) {
    const folder = cache[s.id]?.folders.find((f) => f.path === path);
    if (!folder) {
      error = t("Pasta não encontrada nesta conta.");
      return;
    }
    account = s.id;
    history = "";
    filters = {
      ...defaults(),
      folder: folder.role && ["inbox", "sent", "archive"].includes(folder.role) ? folder.role : "/" + path,
    };
  }
  function star() {
    if (!selected || !currentFolder) return;
    const row = favorite ?? createItem({ kind: "folder", path: currentFolder.path, title: currentFolder.name });
    void change(selected, row, !!favorite);
  }
  const selectedHit = $derived(shown.find((h) => h.key === history));
  const thread = $derived(selectedHit ? conversation(selectedHit, hits) : []);
  const folderMatch = (f: MailFolder) =>
    !filters.folder ||
    (filters.folder.startsWith("/") ? f.path === filters.folder.slice(1) : f.role === filters.folder);
  const more = $derived(
    targets.flatMap((s) =>
      (cache[s.id]?.lists ?? [])
        .filter(
          (l) =>
            l.messages.length < l.total &&
            l.validity &&
            folderMatch(
              cache[s.id]?.folders.find((f) => f.path === l.path) ?? {
                path: l.path,
                name: l.path,
                depth: 0,
                role: l.path === "INBOX" ? "inbox" : null,
              },
            ),
        )
        .map((l) => ({ s, l })),
    ),
  );
  function reset() {
    filters = defaults();
    history = "";
    limit = 50;
    error = "";
  }
  async function toggle(s: ServiceView, included: boolean) {
    const old = items(boards[s.id] ?? [], "inbox")[0];
    const ok = await change(s, {
      ...(old ?? createItem({ kind: "inbox", included }, "inbox")),
      data: { kind: "inbox", included },
    });
    if (!ok) return;
    if (!included && account === s.id) {
      account = "";
      reset();
    }
    if (included && !cache[s.id]) {
      try {
        keep(s, await api.mailCached(s));
      } catch (e) {
        issues[s.id] = String(e);
      }
    }
  }
  // Uma conexão por conta e no máximo duas contas por rodada. A lista de
  // uma conta aparece assim que chega, mesmo que outra esteja fora do ar.
  async function update(s: ServiceView, path?: string, append = false, all = false) {
    const { id } = s;
    if (progress[id] || !alive) return;
    issues[id] = "";
    progress[id] = t("Atualizando");
    try {
      if (s.mailStatus?.state === "offline") {
        issues[id] = t("Sem conexão. Exibindo a cópia local.");
        return;
      }
      const old = cache[id] ?? { folders: [], lists: [] };
      const folders = path && old.folders.length ? old.folders : await api.mailFolders(s, true);
      if (!alive) return;
      const paths = path
        ? [path]
        : all
          ? folders.filter((f) => ["inbox", "sent", "archive", "all"].includes(f.role ?? "")).map((f) => f.path)
          : folders.filter(folderMatch).map((f) => f.path);
      if (!paths.length && filters.folder === "inbox") paths.push("INBOX");
      let lists = old.lists.filter((l) => folders.some((f) => f.path === l.path));
      keep(s, { folders, lists });
      if (!paths.length) issues[id] = t("Pasta não encontrada nesta conta.");
      for (const folder of new Set(paths)) {
        if (!alive) return;
        const previous = append ? lists.find((l) => l.path === folder) : undefined;
        try {
          const page = await api.mailList(
            s,
            folder,
            previous?.messages.length ?? 0,
            "",
            "all",
            previous?.validity ?? null,
            true,
          );
          if (!alive) return;
          const seen = new Set(previous?.messages.map((m) => m.uid));
          const messages = previous
            ? [...previous.messages, ...page.messages.filter((m) => !seen.has(m.uid))]
            : page.messages;
          lists = [...lists.filter((l) => l.path !== folder), { path: folder, ...page, messages }];
          keep(s, { folders, lists });
          updated[id] = Date.now();
        } catch (e) {
          if (isStaleMail(e)) {
            lists = lists.filter((l) => l.path !== folder);
            keep(s, { folders, lists });
            issues[id] = t("A pasta mudou. Atualize a conta.");
          } else issues[id] = t("Falha em {pasta}. A cópia anterior foi mantida.", { pasta: folder });
        }
      }
    } catch (e) {
      issues[id] = String(e);
    } finally {
      delete progress[id];
    }
  }
  async function refresh(list: ServiceView[]) {
    const queue = [...list];
    refreshing = true;
    const path = filters.folder.startsWith("/") ? filters.folder.slice(1) : undefined;
    const all = !filters.folder;
    const worker = async () => {
      while (alive && queue.length) await update(queue.shift()!, path, false, all);
    };
    try {
      await Promise.all([worker(), worker()]);
    } finally {
      refreshing = false;
    }
  }
  function track(h: MailHit) {
    const o = mailOrigin(h);
    if (o)
      follow({
        service: h.account,
        origin: o,
        title: h.message.subject,
        person: o.peer ?? "",
        initial: h.folder.role === "sent" ? "waiting" : "reply",
      });
  }
  async function save() {
    if (!selected || !searchName.trim()) return;
    if (
      await change(
        selected,
        createItem({ kind: "search", title: searchName.trim(), filters: JSON.stringify(filters) }),
      )
    )
      searchName = "";
  }
</script>

{#snippet hit(h: MailHit, small = false)}
  {@const m = h.message}
  <div class="row hit" class:unseen={!m.seen}>
    <button
      class="open"
      onclick={() => openMail(h)}
      disabled={!h.validity}
      title={h.validity ? t("Abrir no leitor") : t("Atualize a conta para abrir esta mensagem.")}
    >
      <span class="line spread">
        <span class="line grow"
          ><span class="dot" style:background={serviceColor(h.account)}></span>
          <span class="cut grow"
            >{h.folder.role === "sent" ? t("Para {nome}", { nome: who(m.to[0]) }) : who(m.from)}</span
          ></span
        >
        <small>{when(m.date)}</small>
      </span>
      <span class="subject cut">{m.subject || t("(sem assunto)")}</span>
      {#if !small && m.preview}<span class="muted cut">{m.preview}</span>{/if}
      <span class="meta cut">{accountLabel(h.account)} · {h.folder.name} · {size(m.size)}</span>
      {#if m.hasAttachments || h.tags.length || !h.validity}
        <span class="line">
          {#if m.hasAttachments}<span class="meta"><Paperclip size={12} /> {t("Com anexos")}</span>{/if}
          {#each h.tags as tag (tag)}<span class="flag">{tag}</span>{/each}
          {#if !h.validity}<span class="tag">{t("Atualize para abrir")}</span>{/if}
        </span>
      {/if}
    </button>
    <span class="tools">
      {#if !small}
        <button
          class="icon-btn"
          title={t("Histórico entre pastas")}
          aria-label={t("Histórico entre pastas")}
          aria-expanded={history === h.key}
          onclick={() => (history = history === h.key ? "" : h.key)}><MessagesSquare size={16} /></button
        >
      {/if}
      <button
        class="icon-btn"
        title={t("Criar pendência")}
        aria-label={t("Criar pendência")}
        disabled={!h.validity}
        onclick={() => track(h)}><ListPlus size={17} /></button
      >
    </span>
  </div>
{/snippet}

<div class="stack">
  <div class="line spread">
    <h3>{t("Caixa unificada")}</h3>
    {#if connected.length}
      <button
        class="btn"
        disabled={refreshing || !!Object.keys(progress).length}
        onclick={() => refresh(targets)}
      >
        <RotateCw size={14} />{selected ? t("Atualizar conta") : t("Atualizar todas")}
      </button>
    {/if}
  </div>
  {#if !mail.length}
    <div class="empty">{t("Conecte uma conta de e-mail ao leitor do Papeo para reunir mensagens aqui.")}</div>
  {:else}
    <details class="box">
      <summary>{t("Contas incluídas")} · {connected.length}/{mail.length}</summary>
      <div class="stack">
        {#each mail as s (s.id)}
          <div class="line">
            <label class="check grow">
              <input
                type="checkbox"
                checked={connected.some((c) => c.id === s.id)}
                disabled={busy || !boards[s.id] || !!progress[s.id]}
                onchange={(e) => {
                  const v = e.currentTarget.checked;
                  e.currentTarget.checked = !v;
                  void toggle(s, v);
                }}
              />
              {accountLabel(s)}
            </label>
            <small
              >{s.mailStatus?.state === "offline"
                ? t("Sem conexão")
                : updated[s.id]
                  ? when(updated[s.id] / 1000)
                  : t("Cópia local")}</small
            >
            <button
              class="btn"
              disabled={!connected.some((c) => c.id === s.id) || !!progress[s.id] || refreshing}
              onclick={() => refresh([s])}>{t("Atualizar")}</button
            >
          </div>
        {/each}
      </div>
    </details>
    {#if connected.length}
      <div class="line">
        <select
          class="input"
          aria-label={t("Conta de e-mail")}
          bind:value={account}
          onchange={() => {
            if (filters.folder.startsWith("/")) filters.folder = "inbox";
            history = "";
          }}
        >
          <option value="">{t("Todas as contas")}</option>
          {#each connected as s (s.id)}<option value={s.id}>{accountLabel(s)}</option>{/each}
        </select>
        <select class="input" aria-label={t("Pasta")} bind:value={filters.folder}>
          <option value="inbox">{t("Caixa de entrada")}</option>
          <option value="sent">{t("Enviados")}</option>
          <option value="archive">{t("Arquivo")}</option>
          <option value="">{t("Todas as pastas carregadas")}</option>
          {#each folders.filter((f) => !["inbox", "sent", "archive"].includes(f.role ?? "")) as f (f.path)}
            <option value={"/" + f.path}>{f.name}</option>
          {/each}
        </select>
        {#if selected && currentFolder}
          <button
            class="icon-btn"
            disabled={busy}
            aria-pressed={!!favorite}
            aria-label={favorite ? t("Desfavoritar pasta") : t("Favoritar pasta")}
            title={favorite ? t("Desfavoritar pasta") : t("Favoritar pasta")}
            onclick={star}><Star size={16} fill={favorite ? "currentColor" : "none"} /></button
          >
        {/if}
      </div>
      {#if favorites.length}
        <details>
          <summary>{t("Pastas favoritas")} · {favorites.length}</summary>
          {#each favorites as { s, row } (s.id + row.key)}
            <div class="line">
              <button class="btn grow" onclick={() => chooseFolder(s, row.data.path)}
                >{row.data.title} · {accountLabel(s)}</button
              >
              <button
                class="icon-btn"
                aria-label={t("Remover pasta dos favoritos")}
                disabled={busy}
                onclick={() => change(s, row, true)}><X size={15} /></button
              >
            </div>
          {/each}
        </details>
      {/if}
      <div class="line">
        <input
          class="input"
          type="search"
          maxlength="240"
          placeholder={t("Pesquisar nas listas carregadas")}
          aria-label={t("Pesquisar nas listas carregadas")}
          bind:value={filters.query}
        />
        <button class="pill" aria-pressed={filters.files} onclick={() => (filters.files = !filters.files)}
          ><Paperclip size={14} />{t("Anexos")}</button
        >
        <button class="btn" aria-expanded={advanced} onclick={() => (advanced = !advanced)}
          ><SlidersHorizontal size={14} />{t("Filtros")}</button
        >
        <button class="icon-btn" title={t("Limpar filtros")} aria-label={t("Limpar filtros")} onclick={reset}
          ><X size={15} /></button
        >
      </div>
      {#if advanced}
        <div class="box">
          <div class="fields">
            <label class="field"
              >{t("Pessoa ou @domínio")}<input
                class="input"
                maxlength="128"
                bind:value={filters.person}
              /></label
            >
            <label class="field"
              >{t("Situação")}
              <select class="input" bind:value={filters.status}>
                <option value="all">{t("Todas")}</option><option value="unread">{t("Não lidas")}</option>
                <option value="flagged">{t("Com estrela")}</option><option value="answered"
                  >{t("Respondidas")}</option
                >
                <option value="unanswered">{t("Sem marca de resposta")}</option>
              </select>
            </label>
            <label class="field"
              >{t("Desde")}<input type="date" class="input" bind:value={filters.from} /></label
            >
            <label class="field">{t("Até")}<input type="date" class="input" bind:value={filters.until} /></label
            >
            <label class="field"
              >{t("Mínimo em KB")}<input
                class="input"
                inputmode="numeric"
                maxlength="9"
                bind:value={filters.minKb}
              /></label
            >
            <label class="field"
              >{t("Máximo em KB")}<input
                class="input"
                inputmode="numeric"
                maxlength="9"
                bind:value={filters.maxKb}
              /></label
            >
            <label class="field"
              >{t("Etiqueta")}<select class="input" bind:value={filters.tag}
                ><option value="">{t("Todas")}</option>{#each tags as tag}<option>{tag}</option>{/each}</select
              ></label
            >
          </div>
          {#if selected}
            <form
              class="line"
              onsubmit={(e) => {
                e.preventDefault();
                void save();
              }}
            >
              <input
                class="input"
                maxlength="40"
                placeholder={t("Nome da busca")}
                aria-label={t("Nome da busca")}
                bind:value={searchName}
              />
              <button class="btn" disabled={!valid || busy || !searchName.trim()}>{t("Salvar busca")}</button>
            </form>
          {:else}<small>{t("Escolha uma conta para salvar uma busca ou criar regras de etiquetas.")}</small
            >{/if}
        </div>
      {/if}
      {#if saved.length}
        <details>
          <summary>{t("Buscas salvas")} · {saved.length}</summary>
          {#each saved as { s, row } (s.id + row.key)}
            <div class="line">
              <button
                class="btn grow"
                onclick={() => {
                  const next = restoreFilters(row.data.filters);
                  if (next) {
                    account = s.id;
                    filters = next;
                    advanced = true;
                  } else error = t("Não foi possível abrir esta busca.");
                }}>{row.data.title} · {accountLabel(s)}</button
              >
              <button
                class="icon-btn"
                aria-label={t("Remover busca")}
                disabled={busy}
                onclick={() => change(s, row, true)}><Trash2 size={15} /></button
              >
            </div>
          {/each}
        </details>
      {/if}
      {#if selected}
        {#key selected.id}<Rules service={selected} rows={boards[selected.id]} {listed} {busy} {change} />{/key}
      {/if}
      <small
        >{t("Mostrando {total} mensagens das listas locais. Atualizar traz as 50 mais recentes por pasta.", {
          total: shown.length,
        })}</small
      >
      {#if !filters.folder}<small
          >{t("A atualização consulta Entrada, Enviados e Arquivo ou Todos os e-mails.")}</small
        >{/if}
      {#if filters.files}<small
          >{t("A lista indica mensagens com possíveis anexos. Abra a mensagem para ver os arquivos.")}</small
        >{/if}
      {#each targets as s (s.id)}
        {#if progress[s.id] || issues[s.id] || s.mailStatus?.state === "offline"}
          <p class="muted" role="status">
            {accountLabel(s)} · {progress[s.id] || issues[s.id] || t("Sem conexão. Exibindo a cópia local.")}
          </p>
        {/if}
      {/each}
      {#if error || !valid}<div class="notice" role="alert">
          {error || t("Confira o intervalo de datas e tamanhos.")}
        </div>{/if}
      <div>
        {#each shown.slice(0, limit) as h (h.key)}
          {@render hit(h)}
          {#if history === h.key}
            <div class="box detail">
              <div class="line spread">
                <h4>{t("Histórico entre pastas")} · {thread.length}</h4>
                <button
                  class="btn"
                  disabled={!!progress[h.account.id] || refreshing}
                  onclick={() => update(h.account, undefined, false, true)}
                  >{t("Consultar outras pastas")}</button
                >
              </div>
              <p class="muted">
                {t("Apenas vínculos explícitos nesta conta. Cópias da mesma mensagem aparecem uma vez.")}
              </p>
              {#each thread as item (item.key)}{@render hit(item, true)}{/each}
            </div>
          {/if}
        {:else}
          <div class="empty">{t("Nenhuma mensagem nesta seleção. Ajuste os filtros ou atualize a conta.")}</div>
        {/each}
      </div>
      {#if shown.length > limit}<button class="btn" onclick={() => (limit += 50)}>{t("Mostrar mais")}</button
        >{/if}
      {#each more as { s, l } (s.id + l.path)}
        <button class="btn" disabled={!!progress[s.id] || refreshing} onclick={() => update(s, l.path, true)}>
          <ArrowDown size={13} />{t("Carregar mais")} · {accountLabel(s)} · {l.path}
        </button>
      {/each}
    {/if}
  {/if}
</div>

<style>
  .hit .subject {
    font-size: 13px;
  }
  .hit.unseen .subject {
    font-weight: 650;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .detail {
    margin: 6px 0 8px;
    background: var(--bg-sidebar);
  }
  .hit small {
    font-weight: 400;
  }
  @media (max-width: 540px) {
    .tools {
      flex-direction: column;
      gap: 2px;
    }
  }
</style>
