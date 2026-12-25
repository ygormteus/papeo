<script lang="ts">
  import { onDestroy } from "svelte";
  import { Search, ListPlus } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { api, type ServiceView, type TalkRoom } from "../api";
  import { chatTitle, preview } from "../whatsapp/format";
  import { when } from "../mail/format";
  import { fold, type MailHit } from "./mail";
  import { accountLabel, type FollowRequest, type Open, type OpenMail } from "./hub";
  import type { Origin } from "./records";

  let {
    services,
    hits,
    open,
    follow,
    openMail,
    waVersion,
  }: {
    services: ServiceView[];
    hits: MailHit[];
    open: Open;
    follow: FollowRequest;
    openMail: OpenMail;
    waVersion: number;
  } = $props();
  type Result = { service: ServiceView; title: string; text: string; date: number; origin: Origin };
  const wa = $derived(services.filter((s) => s.reader && s.whatsappReader));
  const talks = $derived(services.filter((s) => s.reader && s.talk && !s.talk.site));
  let input = $state("");
  let query = $state("");
  let results = $state.raw<Result[]>([]);
  let rooms = $state.raw<{ s: ServiceView; room: TalkRoom }[]>([]);
  let next = $state<Record<string, number | null>>({});
  let includeTalk = $state(false);
  let roomKey = $state("");
  let errors = $state<string[]>([]);
  let busy = $state(false);
  let searched = $state(false);
  let index = 0;
  let limit = $state(50);
  let readVersion = $state(-1);
  const usable = $derived(readVersion === waVersion);
  const mail = $derived(
    query
      ? hits.filter((h) => h.terms.includes(fold(query))).sort((a, b) => b.message.date - a.message.date)
      : [],
  );
  const visible = $derived(
    results.filter((r) => usable || r.origin.kind !== "whatsapp").sort((a, b) => b.date - a.date),
  );
  onDestroy(() => {
    index++;
  });
  async function searchWa(s: ServiceView, skip: number, n: number) {
    try {
      const page = await api.centralWaSearch(s, query, skip);
      if (n !== index || !usable) return;
      const rows: Result[] = [];
      for (const [c, matches] of page.results) {
        if (c.locked) continue;
        const title = chatTitle(c);
        const text = preview(c.last, c.group);
        if (fold(title + " " + text).includes(fold(query)) && !matches.length)
          rows.push({
            service: s,
            title,
            text,
            date: c.ts,
            origin: { kind: "whatsapp", chat: c.id, message: null },
          });
        for (const m of matches)
          rows.push({
            service: s,
            title,
            text: m.text,
            date: m.ts,
            origin: { kind: "whatsapp", chat: c.id, message: m.id },
          });
      }
      results = [...results, ...rows];
      next[s.id] = page.next;
    } catch (e) {
      if (n === index) errors.push(accountLabel(s) + " · " + String(e));
    }
  }
  async function start() {
    if (busy || input.trim().length < 2) return;
    const n = ++index;
    readVersion = waVersion;
    query = input.trim();
    busy = true;
    searched = true;
    limit = 50;
    results = [];
    errors = [];
    next = {};
    rooms = [];
    roomKey = "";
    const talkOn = includeTalk;
    for (const s of wa) {
      if (n !== index) return;
      await searchWa(s, 0, n);
    }
    if (talkOn)
      for (const s of talks) {
        if (n !== index) return;
        try {
          const list = await api.talkRooms(s, true);
          if (n !== index) return;
          rooms = [...rooms, ...list.map((room) => ({ s, room }))];
          for (const room of list) {
            const text = room.last?.text ?? "";
            if (fold(room.name + " " + text).includes(fold(query))) {
              results = [
                ...results,
                {
                  service: s,
                  title: room.name,
                  text,
                  date: room.activity,
                  origin: { kind: "talk", room: room.token, message: null },
                },
              ];
            }
          }
        } catch (e) {
          if (n === index) errors.push(accountLabel(s) + " · " + String(e));
        }
      }
    if (n === index) busy = false;
  }
  async function inRoom() {
    const entry = rooms.find(({ s, room }) => JSON.stringify([s.id, room.token]) === roomKey);
    if (!entry || busy) return;
    const { s, room } = entry;
    const n = index;
    busy = true;
    try {
      // O endpoint de histórico do leitor usa setReadMarker=0.
      const chunk = await api.talkMessages(s, room.token);
      if (n !== index) return;
      const rows: Result[] = [];
      for (const m of chunk.messages) {
        const text = [m.author, m.text, ...m.files.map((f) => f.name)].join(" ");
        if (!m.system && fold(text).includes(fold(query)))
          rows.push({
            service: s,
            title: room.name,
            text,
            date: m.time,
            origin: { kind: "talk", room: room.token, message: m.id },
          });
      }
      results = [
        ...results.filter(
          (r) => r.service.id !== s.id || r.origin.kind !== "talk" || r.origin.room !== room.token,
        ),
        ...rows,
      ];
      if (!rows.length) errors.push(t("Sem resultados nas últimas mensagens de {sala}.", { sala: room.name }));
    } catch (e) {
      if (n === index) errors.push(String(e));
    } finally {
      busy = false;
    }
  }
</script>

<div class="stack">
  <h3>{t("Buscar nos leitores")}</h3>
  <small
    >{t(
      "Pesquisa nas listas locais de e-mail e no histórico das 12 conversas mais recentes por conta de WhatsApp. Conversas trancadas ficam de fora.",
    )}</small
  >
  <form
    class="stack"
    onsubmit={(e) => {
      e.preventDefault();
      void start();
    }}
  >
    <div class="line">
      <input
        class="input"
        type="search"
        aria-label={t("Buscar nos leitores")}
        placeholder={t("Pessoa, assunto ou trecho")}
        minlength="2"
        maxlength="160"
        required
        bind:value={input}
      />
      <button class="btn btn-primary" disabled={busy || input.trim().length < 2}
        ><Search size={15} />{t("Buscar")}</button
      >
    </div>
    {#if talks.length}
      <label class="check"
        ><input type="checkbox" bind:checked={includeTalk} />{t(
          "Consultar salas e últimas prévias do Talk no servidor",
        )}</label
      >
    {/if}
  </form>
  {#if rooms.length}
    <div class="line">
      <select class="input" bind:value={roomKey} aria-label={t("Sala do Talk")}>
        <option value="">{t("Escolha uma sala")}</option>
        {#each rooms as { s, room }}<option value={JSON.stringify([s.id, room.token])}
            >{room.name} · {s.name}</option
          >{/each}
      </select>
      <button class="btn" disabled={!roomKey || busy} onclick={inRoom}
        >{t("Buscar nas últimas 50 mensagens")}</button
      >
    </div>
  {/if}
  {#if busy}<small role="status">{t("Buscando…")}</small>{/if}
  {#if searched}
    <div class="line">
      <strong>{t("Resultados para {termo}", { termo: query })}</strong><span class="tag"
        >{visible.length + mail.length}</span
      >
    </div>
    {#if !usable && wa.length}<p class="muted">{t("A lista do WhatsApp mudou. Busque novamente.")}</p>{/if}
    {#each errors as e}<p class="muted" role="status">{e}</p>{/each}
    <div>
      {#each visible.slice(0, limit) as r}
        <div class="row">
          <button class="open" onclick={() => open(r.service, r.origin, r.title)}>
            <strong class="cut">{r.title}</strong><span class="cut">{r.text}</span>
            <span class="meta cut">{accountLabel(r.service)} · {when(r.date)}</span>
          </button>
          <button
            class="icon-btn"
            aria-label={t("Criar pendência")}
            title={t("Criar pendência")}
            onclick={() =>
              follow({ service: r.service, origin: r.origin, title: r.text || r.title, person: r.title })}
            ><ListPlus size={17} /></button
          >
        </div>
      {/each}
      {#each mail.slice(0, limit) as h (h.key)}
        <div class="row">
          <button class="open" onclick={() => openMail(h)}>
            <strong class="cut">{h.message.subject || t("(sem assunto)")}</strong>
            <span class="cut">{h.message.preview}</span>
            <span class="meta cut">{accountLabel(h.account)} · {h.folder.name} · {when(h.message.date)}</span>
          </button>
        </div>
      {/each}
    </div>
    {#if visible.length > limit || mail.length > limit}<button class="btn" onclick={() => (limit += 50)}
        >{t("Mostrar mais")}</button
      >{/if}
    {#if usable}
      {#each wa.filter((s) => next[s.id] != null) as s (s.id)}
        <button
          class="btn"
          disabled={busy}
          onclick={async () => {
            busy = true;
            await searchWa(s, next[s.id]!, index);
            busy = false;
          }}
        >
          {t("Buscar nas próximas conversas")} · {s.name}
        </button>
      {/each}
    {/if}
    {#if !mail.length && !visible.length && !busy}<div class="empty">
        {t("Nenhum resultado nas fontes consultadas.")}
      </div>{/if}
  {/if}
  <small>{t("Nos serviços que usam o site, a busca continua dentro do próprio serviço.")}</small>
</div>
