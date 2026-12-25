<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { Inbox, ListTodo, Search, Send, Users, Columns2, X, ShieldCheck } from "@lucide/svelte";
  import { api, onCentralChange, type ServiceView, type Snapshot, type Split, type MailCache } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "../Modal.svelte";
  import { items, phaseAt, type Item } from "./records";
  import { mailHits, mailOrigin } from "./mail";
  import { accountLabel, type Boards, type Change, type Open, type OpenMail, type StartFollow } from "./hub";
  import MailPanel from "./MailPanel.svelte";
  import PendingPanel from "./PendingPanel.svelte";
  import FollowEditor from "./FollowEditor.svelte";
  import SearchPanel from "./SearchPanel.svelte";
  import Contacts from "./Contacts.svelte";
  import Workspaces from "./Workspaces.svelte";
  import Outbox from "./Outbox.svelte";
  import "./hub.css";

  let {
    services,
    initial,
    active,
    split,
    onclose,
    onselect,
    onchat,
    onmail,
    onworkspace,
  }: {
    services: ServiceView[];
    initial: "mail" | "pending" | "new";
    active: ServiceView | null;
    split: Split | null;
    onclose: () => void;
    onselect: (id: string) => void;
    onchat: (s: ServiceView, o: import("./records").Origin) => void;
    onmail: (s: ServiceView, folder: string, uid: number, validity: number, title: string) => void;
    onworkspace: (request: Promise<Snapshot>) => void;
  } = $props();
  const mail = $derived(services.filter((s) => s.mail && s.reader));
  type Tab = "mail" | "pending" | "search" | "contacts" | "outbox" | "spaces";
  let tab = $state<Tab>(untrack(() => (initial === "mail" && mail.length ? "mail" : "pending")));
  let boards = $state.raw<Boards>({});
  let cache = $state.raw<Record<string, MailCache>>({});
  let failed = $state<Record<string, string>>({});
  let cacheFailed = $state<Record<string, string>>({});
  let error = $state("");
  let editing = $state<StartFollow | null>(null);
  let now = $state(Date.now());
  let busy = $state(false);
  let live = true;
  let waVersion = $state(0);
  const seq = new Map<string, number>();
  const connected = $derived(
    mail.filter((s) => boards[s.id] && items(boards[s.id], "inbox")[0]?.data.included !== false),
  );
  const hits = $derived(
    connected.flatMap((s) =>
      cache[s.id]
        ? mailHits(
            s,
            cache[s.id],
            items(boards[s.id], "rule").map((r) => r.data),
          )
        : [],
    ),
  );
  const due = $derived(
    services.reduce(
      (count, s) =>
        count + items(boards[s.id] ?? [], "follow").filter((r) => phaseAt(r.data, now) === "reply").length,
      0,
    ),
  );
  const tabs = $derived([
    { id: "mail" as const, icon: Inbox, label: t("Caixa unificada") },
    { id: "pending" as const, icon: ListTodo, label: t("Pendências"), count: due },
    { id: "search" as const, icon: Search, label: t("Buscar nos leitores") },
    { id: "contacts" as const, icon: Users, label: t("Contatos") },
    { id: "outbox" as const, icon: Send, label: t("Envios") },
    { id: "spaces" as const, icon: Columns2, label: t("Espaços de trabalho") },
  ]);

  const accept = (s: ServiceView, rows: Item[]) => {
    seq.set(s.id, (seq.get(s.id) ?? 0) + 1);
    boards = { ...boards, [s.id]: rows };
    delete failed[s.id];
  };

  async function read(s: ServiceView) {
    const ticket = (seq.get(s.id) ?? 0) + 1;
    seq.set(s.id, ticket);
    try {
      const rows = await api.centralList(s);
      if (live && seq.get(s.id) === ticket) accept(s, rows);
    } catch (e) {
      if (live && seq.get(s.id) === ticket) failed[s.id] = String(e);
    }
  }
  function keep(s: ServiceView, next: MailCache) {
    if (!live) return;
    delete cacheFailed[s.id];
    cache = { ...cache, [s.id]: next };
  }
  async function readCache(s: ServiceView) {
    if (
      !live ||
      cache[s.id] ||
      !s.mail ||
      !s.reader ||
      !boards[s.id] ||
      items(boards[s.id], "inbox")[0]?.data.included === false
    )
      return;
    try {
      const stored = await api.mailCached(s);
      if (!cache[s.id]) keep(s, stored);
    } catch (e) {
      // Não confundir "sem mensagens" com uma falha do cofre ou do disco.
      if (live && !cache[s.id]) cacheFailed[s.id] = String(e);
    }
  }
  async function warm() {
    const list = services.slice();
    async function worker() {
      while (live && list.length) {
        const s = list.shift()!;
        await read(s);
        await readCache(s);
      }
    }
    await Promise.all([worker(), worker()]);
  }
  const change: Change = async (s, row, remove = false) => {
    if (busy || !live) return false;
    busy = true;
    error = "";
    try {
      const result = await api.centralChange(s, row, remove);
      if (live) accept(s, result);
      return live;
    } catch (e) {
      error = String(e);
      if (live) await read(s);
      return false;
    } finally {
      busy = false;
    }
  };
  function follow(data: StartFollow) {
    editing = data;
  }
  const open: Open = (s, o, title) => {
    if (o.kind === "mail" && (!o.validity || !s.reader)) {
      error = t("Abra esta conta no leitor e atualize a lista.");
      return;
    }
    if ((o.kind === "talk" || o.kind === "whatsapp") && !s.reader) {
      error = t("Abra esta conta no leitor e atualize a lista.");
      return;
    }
    onclose();
    if (o.kind === "mail") onmail(s, o.folder, o.uid, o.validity, title);
    else if (o.kind === "talk" || o.kind === "whatsapp") onchat(s, o);
    else onselect(s.id);
  };
  const openMail: OpenMail = (h) => {
    const o = mailOrigin(h);
    if (o) open(h.account, o, h.message.subject);
    else error = t("Abra esta conta no leitor e atualize a lista.");
  };
  function select(id: string) {
    onclose();
    onselect(id);
  }
  onMount(() => {
    const unlisten = onCentralChange((id) => {
      const s = services.find((s) => s.id === id);
      if (s && live) {
        if (s.whatsappReader) {
          waVersion++;
          if (editing?.service.id === id) editing = null;
          const next = { ...boards };
          delete next[id];
          boards = next;
        }
        void read(s);
      }
    });
    void warm();
    if (initial === "new" && active?.inMode && !active.reader)
      follow({
        service: active,
        origin: { kind: "site" },
        title: active.chat ?? "",
        person: active.chat ?? "",
      });
    const clock = setInterval(() => (now = Date.now()), 30000);
    return () => {
      live = false;
      clearInterval(clock);
      void unlisten.then((f) => f());
    };
  });
</script>

<Modal label={t("Central de comunicação")} width={1010} {onclose} flush>
  <div class="comm">
    <header class="hub-head">
      <h2>{t("Central de comunicação")}</h2>
      <span class="privacy"><ShieldCheck size={15} />{t("Só contas deste modo")}</span>
      <button class="icon-btn" aria-label={t("Fechar")} onclick={onclose}><X size={18} /></button>
    </header>
    <div class="hub-layout">
      <nav aria-label={t("Central de comunicação")}>
        {#each tabs as item (item.id)}
          <button
            class:chosen={tab === item.id}
            aria-current={tab === item.id ? "page" : undefined}
            onclick={() => {
              tab = item.id;
              error = "";
            }}
          >
            <item.icon size={16} />{item.label}
            {#if item.count}<span class="count">{item.count}</span>{/if}
          </button>
        {/each}
      </nav>
      <div class="hub-main">
        {#if error}<div class="notice" role="alert">
            {error}<button class="icon-btn" aria-label={t("Fechar")} onclick={() => (error = "")}
              ><X size={15} /></button
            >
          </div>{/if}
        {#each services.filter((s) => failed[s.id]) as s (s.id)}
          <div class="notice" role="alert">
            {accountLabel(s)} · {failed[s.id]}<button
              class="btn"
              onclick={() => read(s).then(() => readCache(s))}>{t("Tentar de novo")}</button
            >
          </div>
        {/each}
        {#each connected.filter((s) => cacheFailed[s.id]) as s (s.id)}
          <div class="notice" role="alert">
            {accountLabel(s)} · {cacheFailed[s.id]}<button class="btn" onclick={() => readCache(s)}
              >{t("Tentar de novo")}</button
            >
          </div>
        {/each}
        {#if tab === "mail"}
          <MailPanel {mail} {connected} {cache} {hits} {boards} {change} {follow} {openMail} {keep} {busy} />
        {:else if tab === "pending"}
          <PendingPanel
            {services}
            {active}
            {boards}
            {hits}
            {now}
            {busy}
            {change}
            {follow}
            {open}
            {openMail}
            onrefresh={() => (tab = "mail")}
          />
        {:else if tab === "search"}
          <SearchPanel {services} {hits} {open} {follow} {openMail} {waVersion} />
        {:else if tab === "contacts"}
          <Contacts {services} {boards} {change} {busy} {openMail} {hits} {follow} {open} />
        {:else if tab === "outbox"}
          <Outbox {mail} {select} />
        {:else}
          <Workspaces
            {services}
            {split}
            {boards}
            {busy}
            {change}
            onopen={(p) => {
              onclose();
              onworkspace(p);
            }}
          />
        {/if}
      </div>
    </div>
  </div>
</Modal>

{#if editing}
  {@const data = editing}
  <FollowEditor {...data} onclose={() => (editing = null)} onsaved={(rows) => accept(data.service, rows)} />
{/if}
