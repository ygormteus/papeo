<script lang="ts">
  import { AtSign, CalendarClock, CircleAlert, Ellipsis, Folder, FolderPlus, Globe, ListFilter, PenLine, Signature } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import type { MailFolder, ServiceView } from "../api";
  import { ROLE_ICON, folderName, unseenOf } from "./folders";

  let {
    folders,
    folder,
    unread,
    mailStatus,
    dropOn = $bindable(),
    oncompose,
    onchoose,
    ondragover,
    ondrop,
    onsignature,
    onaliases,
    onrules,
    onsite,
    scheduled = 0,
    scheduledOn = false,
    scheduledWarn = false,
    onscheduled = () => {},
    canManage = true,
    onmenu,
  }: {
    folders: MailFolder[];
    /** Caminho da pasta aberta. */
    folder: string;
    unread: number;
    mailStatus: ServiceView["mailStatus"];
    /** Pasta sob o arrasto (spec 28). */
    dropOn: string | null;
    oncompose: () => void;
    onchoose: (path: string) => void;
    ondragover: (e: DragEvent, path: string) => void;
    ondrop: (e: DragEvent, f: MailFolder) => void;
    onsignature: () => void;
    onaliases: () => void;
    onrules: () => void;
    onsite: () => void;
    /** Agendados da conta (spec 41): a pasta virtual só aparece com itens. */
    scheduled?: number;
    scheduledOn?: boolean;
    /** Selo de atenção: algum precisa da pessoa, ou o app não abre sozinho. */
    scheduledWarn?: boolean;
    onscheduled?: () => void;
    /** Sem rede, as pastas não mudam (spec 73). */
    canManage?: boolean;
    /** Menu da pasta, ou criar na raiz (`null`). */
    onmenu: (at: { x: number; y: number }, f: MailFolder | null) => void;
  } = $props();

  const status = $derived(mailStatus?.state);
  function menuAt(e: MouseEvent, f: MailFolder | null) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    onmenu({ x: r.left, y: r.bottom + 4 }, f);
  }
</script>

<nav class="folders" aria-label={t("Pastas")}>
  <button class="btn btn-primary compose" onclick={() => oncompose()}>
    <PenLine size={15} /> {t("Escrever")}
  </button>
  <ul>
    {#each folders as f (f.path)}
      {@const Icon = f.role ? ROLE_ICON[f.role] : Folder}
      {@const n = unseenOf(f, unread)}
      <li
        class="row"
        oncontextmenu={(e) => {
          e.preventDefault();
          if (canManage) onmenu({ x: e.clientX, y: e.clientY }, f);
        }}
      >
        <button
          class="folder"
          class:on={f.path === folder && !scheduledOn}
          class:drop={dropOn === f.path}
          style:padding-left="{10 + Math.min(f.depth, 4) * 12}px"
          onclick={() => onchoose(f.path)}
          ondragover={(e) => ondragover(e, f.path)}
          ondragleave={() => {
            if (dropOn === f.path) dropOn = null;
          }}
          ondrop={(e) => ondrop(e, f)}
          title={n ? t("{pasta}: {n} não lidas", { pasta: folderName(f), n }) : folderName(f)}
        >
          <Icon size={15} />
          <span>{folderName(f)}</span>
          {#if n}<span class="count" aria-label={t("{n} não lidas", { n })}>{n}</span>{/if}
        </button>
        {#if canManage}
          <button class="more" aria-haspopup="menu" aria-label={t("Opções de {pasta}", { pasta: folderName(f) })}
            title={t("Opções de {pasta}", { pasta: folderName(f) })} onclick={(e) => menuAt(e, f)}><Ellipsis size={15} /></button>
        {/if}
      </li>
    {/each}
    {#if scheduled}
      <li>
        <button class="folder" class:on={scheduledOn} onclick={onscheduled} title={t("Agendados")}>
          <CalendarClock size={15} />
          <span>{t("Agendados")}</span>
          {#if scheduledWarn}<span class="warn" aria-label={t("Precisa de atenção")}><CircleAlert size={13} /></span>{/if}
          <span class="count muted">{scheduled}</span>
        </button>
      </li>
    {/if}
    {#if folders.length}
      <li>
        <button class="folder new" disabled={!canManage} title={canManage ? undefined : t("Sem conexão")} onclick={(e) => menuAt(e, null)}>
          <FolderPlus size={15} /> <span>{t("Nova pasta…")}</span>
        </button>
      </li>
    {/if}
  </ul>
  <div class="foot">
    {#if status === "offline" || status === "auth"}
      <p class="status" title={mailStatus && "detail" in mailStatus ? String(mailStatus.detail ?? "") : ""}>
        <CircleAlert size={13} /> {status === "auth" ? t("Login recusado") : t("Sem conexão")}
      </p>
    {/if}
    <button class="link-btn" onclick={onsignature}><Signature size={13} /> {t("Assinatura")}</button>
    <button class="link-btn" onclick={onaliases}><AtSign size={13} /> {t("Meus endereços")}</button>
    <button class="link-btn" onclick={onrules}><ListFilter size={13} /> {t("Regras")}</button>
    <button class="link-btn" onclick={onsite}><Globe size={13} /> {t("Abrir no site")}</button>
  </div>
</nav>

<style>
  .folders {
    display: flex;
    flex-direction: column;
    border-right: 1px solid var(--border);
    background: var(--bg-subtle);
    min-height: 0;
  }
  .compose {
    margin: 12px;
    justify-content: center;
  }
  .folders ul {
    list-style: none;
    margin: 0;
    padding: 0 6px;
    overflow-y: auto;
    flex: 1;
  }
  .folder {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    text-align: left;
    font-size: 13.5px;
    cursor: pointer;
  }
  .folder span:first-of-type {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row {
    position: relative;
  }
  /* O botão aparece com o ponteiro ou o foco na linha, no lugar do número. */
  .more {
    position: absolute;
    top: 50%;
    right: 4px;
    transform: translateY(-50%);
    display: inline-flex;
    padding: 4px;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    color: var(--text-muted);
    cursor: pointer;
    opacity: 0;
  }
  .row:hover .more,
  .row:focus-within .more {
    opacity: 1;
  }
  .more:hover {
    color: var(--text);
  }
  .row:hover .count,
  .row:focus-within .count {
    visibility: hidden;
  }
  .folder.new {
    color: var(--text-muted);
  }
  .folder:hover {
    background: var(--bg-hover);
  }
  .folder.on {
    background: var(--bg-hover);
    font-weight: 600;
  }
  .count {
    font-size: 12px;
    font-weight: 600;
    color: var(--primary);
  }
  .count.muted {
    color: var(--text-muted);
  }
  .warn {
    display: inline-flex;
    color: var(--warn-text);
  }
  .foot {
    padding: 10px 12px;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .foot .link-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
  }
  .status {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--warn-text);
  }
  .folder.drop {
    outline: 2px dashed var(--accent, var(--text));
    outline-offset: -2px;
  }
  /* Janela estreita: pastas somem; lista ou mensagem ocupam a tela. */
  @container reader (max-width: 980px) {
    .folders {
      display: none;
    }
  }
</style>
