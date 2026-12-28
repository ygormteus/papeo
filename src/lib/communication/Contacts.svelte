<script lang="ts">
  import { untrack } from "svelte";
  import { Plus, Unlink, Trash2 } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import type { ServiceView } from "../api";
  import { items, createItem, labelList, type Of } from "./records";
  import { fold, type MailHit } from "./mail";
  import { accountLabel, type Boards, type Change, type Open, type OpenMail, type FollowRequest } from "./hub";
  let {
    services,
    boards,
    busy,
    change,
    hits,
    openMail,
    follow,
    open,
  }: {
    services: ServiceView[];
    boards: Boards;
    busy: boolean;
    change: Change;
    hits: MailHit[];
    openMail: OpenMail;
    follow: FollowRequest;
    open: Open;
  } = $props();
  type Link = { s: ServiceView; row: Of<"contact"> };
  let query = $state("");
  let name = $state("");
  let address = $state("");
  let labels = $state("");
  let group = $state("");
  let serviceId = $state(untrack(() => services[0].id));
  let form = $state(false);
  let limit = $state(40);
  const service = $derived(services.find((s) => s.id === serviceId));
  const groups = $derived.by(() => {
    const people = new Map<string, Link[]>();
    for (const s of services)
      for (const row of items(boards[s.id] ?? [], "contact")) {
        if (!people.has(row.data.group)) people.set(row.data.group, []);
        people.get(row.data.group)!.push({ s, row });
      }
    return [...people].map(([id, links]) => ({
      id,
      links,
      name: links[0].row.data.name,
      terms: fold(
        links
          .flatMap(({ row, s }) => [row.data.name, row.data.address, accountLabel(s), ...row.data.labels])
          .join(" "),
      ),
    }));
  });
  const visible = $derived(groups.filter((p) => p.terms.includes(fold(query))));
  const offered = $derived.by(() => {
    if (!service) return [];
    const suggestions = new Set<string>();
    for (const f of items(boards[service.id] ?? [], "follow"))
      if (f.data.person) suggestions.add(f.data.person);
    for (const h of hits)
      if (h.account.id === service.id) {
        const peer = h.folder.role === "sent" ? h.message.to[0] : h.message.from;
        if (peer?.email) suggestions.add(peer.email);
      }
    return [...suggestions].slice(0, 100);
  });
  function begin(id = "", title = "") {
    group = id;
    name = title;
    address = "";
    labels = "";
    form = true;
  }
  const duplicate = $derived(
    items(boards[serviceId] ?? [], "contact").some(
      (r) => r.data.address.toLowerCase() === address.trim().toLowerCase(),
    ),
  );
  async function add() {
    if (
      !service ||
      !name.trim() ||
      !address.trim() ||
      duplicate ||
      (group && !groups.some((g) => g.id === group))
    )
      return;
    const data = {
      kind: "contact" as const,
      group: group || crypto.randomUUID(),
      name: name.trim(),
      address: address.trim(),
      labels: labelList(labels),
    };
    if (await change(service, createItem(data))) {
      form = false;
      query = "";
    }
  }
  function related(x: Link) {
    if (!x.s.mail) return [];
    const address = x.row.data.address.toLowerCase();
    return hits
      .filter(
        (h) =>
          h.account.id === x.s.id &&
          [h.message.from, ...h.message.to].some((a) => a.email.toLowerCase() === address),
      )
      .sort((a, b) => b.message.date - a.message.date)
      .slice(0, 3);
  }
</script>

<div class="stack">
  <div class="line spread">
    <h3>{t("Contatos")}</h3>
    <button class="btn" onclick={() => begin()}><Plus size={15} />{t("Novo contato")}</button>
  </div>
  <small
    >{t(
      "Associe endereços e conversas manualmente. Pessoas com nomes iguais continuam separadas. Cada vínculo fica na sua conta.",
    )}</small
  >
  {#if form}
    <form
      class="box"
      onsubmit={(e) => {
        e.preventDefault();
        void add();
      }}
    >
      <div class="fields">
        <label class="field"
          >{t("Vincular a")}
          <select class="input" bind:value={group}>
            <option value="">{t("Novo contato")}</option>
            {#each groups as g (g.id)}<option value={g.id}>{g.name} · {g.links[0].row.data.address}</option
              >{/each}
          </select>
        </label>
        <label class="field"
          >{t("Conta")}<select class="input" bind:value={serviceId} onchange={() => (address = "")}>
            {#each services as s (s.id)}<option value={s.id}>{accountLabel(s)}</option>{/each}
          </select></label
        >
        <label class="field">{t("Nome")}<input class="input" required maxlength="80" bind:value={name} /></label
        >
        <label class="field"
          >{t("E-mail, telefone ou conversa")}
          <input class="input" list="comm-people" required maxlength="126" bind:value={address} />
          <datalist id="comm-people"
            >{#each offered as addr (addr)}<option value={addr}></option>{/each}</datalist
          >
        </label>
      </div>
      <label class="field"
        >{t("Etiquetas separadas por vírgula")}<input
          class="input"
          maxlength="150"
          bind:value={labels}
        /></label
      >
      {#if duplicate}<p class="muted">{t("Esta identificação já está vinculada nesta conta.")}</p>{/if}
      <div class="line">
        <button
          class="btn btn-primary"
          disabled={busy || duplicate || !name.trim() || !address.trim() || !boards[serviceId]}
          >{t("Salvar vínculo")}</button
        >
        <button type="button" class="btn" onclick={() => (form = false)}>{t("Cancelar")}</button>
      </div>
    </form>
  {/if}
  <input
    class="input"
    type="search"
    placeholder={t("Buscar pessoa, conta ou etiqueta")}
    aria-label={t("Buscar pessoa, conta ou etiqueta")}
    bind:value={query}
  />
  {#each visible.slice(0, limit) as p (p.id)}
    <article class="box">
      <div class="line spread">
        <h4>{p.name}</h4>
        <button class="btn" onclick={() => begin(p.id, p.name)}
          ><Plus size={14} />{t("Vincular outra conta")}</button
        >
      </div>
      {#each p.links as link (link.s.id + link.row.key)}
        {@const s = link.s}
        {@const r = link.row}
        <div class="line">
          <div class="grow">
            <strong>{r.data.address}</strong>
            <p class="muted">{accountLabel(s)}</p>
          </div>
          {#each r.data.labels as tag (tag)}<button class="tag" onclick={() => (query = tag)}>{tag}</button
            >{/each}
          <button
            class="btn"
            onclick={() => follow({ service: s, origin: { kind: "site" }, title: "", person: r.data.address })}
            >{t("Criar pendência")}</button
          >
          {#if p.links.length > 1}
            <button
              class="icon-btn"
              disabled={busy}
              title={t("Separar contato")}
              aria-label={t("Separar contato")}
              onclick={() => change(s, { ...r, data: { ...r.data, group: crypto.randomUUID() } })}
              ><Unlink size={15} /></button
            >
          {/if}
          <button
            class="icon-btn"
            disabled={busy}
            title={t("Remover vínculo")}
            aria-label={t("Remover vínculo")}
            onclick={() => change(s, r, true)}><Trash2 size={15} /></button
          >
        </div>
        {#each related(link) as h (h.key)}
          <button class="open" onclick={() => openMail(h)}
            ><span class="cut">{h.message.subject || t("(sem assunto)")}</span></button
          >
        {/each}
        {#each items(boards[s.id], "follow").filter((x) => x.data.person.toLowerCase() === r.data.address.toLowerCase()) as x (x.key)}
          <button class="open" onclick={() => open(s, x.data.origin, x.data.title)}
            ><span class="cut">{t("Pendência")} · {x.data.title}</span></button
          >
        {/each}
      {/each}
    </article>
  {:else}
    <div class="empty">{t("Nenhum contato vinculado nesta seleção.")}</div>
  {/each}
  {#if visible.length > limit}<button class="btn" onclick={() => (limit += 40)}>{t("Mostrar mais")}</button
    >{/if}
</div>
