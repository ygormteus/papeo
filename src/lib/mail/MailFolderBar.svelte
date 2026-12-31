<script lang="ts">
  import { AtSign, CalendarClock, CircleAlert, Folder, Globe, ListFilter, PenLine, Signature } from "@lucide/svelte";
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
  } = $props();

  const status = $derived(mailStatus?.state);
</script>

<nav class="folders" aria-label={t("Pastas")}>
  <button class="btn btn-primary compose" onclick={() => oncompose()}>
    <PenLine size={15} /> {t("Escrever")}
  </button>
  <ul>
    {#each folders as f (f.path)}
      {@const Icon = f.role ? ROLE_ICON[f.role] : Folder}
      {@const n = unseenOf(f, unread)}
      <li>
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
