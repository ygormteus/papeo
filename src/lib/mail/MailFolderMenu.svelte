<script module lang="ts">
  export type FolderChange =
    | { kind: "created"; path: string }
    | { kind: "renamed"; from: string; path: string }
    | { kind: "deleted"; path: string }
    | { kind: "emptied"; path: string }
    /** Não deu certo, mas parte pode ter mudado no servidor. */
    | { kind: "unsure"; path: string };
</script>

<script lang="ts">
  // Criar, renomear, excluir e esvaziar pastas (spec 73): o menu da pasta e
  // as perguntas. Quem decide se pode é o servidor; aqui só o óbvio.
  import { Eraser, FolderPlus, Pencil, Trash2 } from "@lucide/svelte";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import ContextMenu from "../ContextMenu.svelte";
  import Modal from "../Modal.svelte";
  import { api, errorMessage, type MailEmptying, type MailFolder, type MenuItem, type ServiceView } from "../api";
  import { t, tk } from "../i18n.svelte";
  import { folderName } from "./folders";

  let {
    service,
    at,
    onchanged,
    ontoast,
    onclose,
  }: {
    service: ServiceView;
    /** Onde abrir o menu e a pasta clicada; `null`: criar na raiz. */
    at: { x: number; y: number; folder: MailFolder | null };
    onchanged: (change: FolderChange) => void;
    ontoast: (text: string) => void;
    onclose: () => void;
  } = $props();

  type Step = "menu" | "create" | "rename" | "delete" | "empty";
  // svelte-ignore state_referenced_locally
  let step = $state<Step>(at.folder ? "menu" : "create");
  let name = $state("");
  let busy = $state(false);
  let error = $state("");
  let seen = $state<MailEmptying | null>(null);
  // svelte-ignore state_referenced_locally
  const folder = at.folder;
  const label = $derived(folder ? folderName(folder) : "");
  const gmail = $derived(/(^|\.)(gmail|googlemail)\.com$/i.test(service.mail?.host ?? ""));

  /** `true`: o menu abriu um passo seguinte em vez de só fechar. */
  let chosen = false;
  const go = (next: Step) => () => {
    chosen = true;
    step = next;
  };
  const items: MenuItem[] = [
    ...(folder && !folder.role
      ? [
          { label: tk("Renomear…"), icon: Pencil, run: () => { name = folder.name; go("rename")(); } },
        ]
      : []),
    { label: tk("Nova pasta aqui dentro…"), icon: FolderPlus, run: go("create") },
    ...(folder?.role === "trash" || folder?.role === "junk"
      ? [{ label: tk("Esvaziar…"), icon: Eraser, danger: true, run: () => { go("empty")(); void count(); } }]
      : []),
    ...(folder && !folder.role ? [{ label: tk("Excluir pasta…"), icon: Trash2, danger: true, run: go("delete") }] : []),
  ];
  // O menu fecha antes de rodar a escolha.
  const menuClosed = () => void Promise.resolve().then(() => { if (!chosen) onclose(); });

  /** `gone`: as mensagens desta pasta podem ter saído mesmo com o erro. */
  async function act(run: () => Promise<void>, gone = false) {
    if (busy) return;
    busy = true;
    error = "";
    try {
      await run();
      onclose();
    } catch (err) {
      error = errorMessage(err);
      // Sem resposta, o servidor pode ter feito: a lista é relida (R8).
      onchanged({ kind: "unsure", path: gone && folder ? folder.path : "" });
    } finally {
      busy = false;
    }
  }

  function save(e: SubmitEvent) {
    e.preventDefault();
    const text = name.trim();
    if (!text) {
      error = t("Dê um nome à pasta.");
      return;
    }
    if (step === "rename" && folder) {
      if (text === folder.name) return onclose();
      return void act(async () => {
        const done = await api.mailFolderRename(service, folder.path, text);
        onchanged({ kind: "renamed", from: folder.path, path: done.path });
        ontoast(done.notice ?? t("Pasta renomeada."));
      });
    }
    void act(async () => {
      const path = await api.mailFolderCreate(service, folder?.path ?? null, text);
      onchanged({ kind: "created", path });
      ontoast(t("Pasta criada."));
    });
  }

  const remove = () =>
    act(async () => {
      if (!folder) return;
      await api.mailFolderDelete(service, folder.path);
      onchanged({ kind: "deleted", path: folder.path });
      ontoast(t("Pasta excluída."));
    }, true);

  async function count() {
    if (!folder) return;
    try {
      seen = await api.mailFolderEmpty(service, folder.path);
    } catch (err) {
      error = errorMessage(err);
    }
  }
  const empty = () => {
    const what = seen;
    if (!folder || !what) return;
    if (!what.count) return onclose();
    void act(async () => {
      await api.mailFolderEmpty(service, folder.path, what);
      onchanged({ kind: "emptied", path: folder.path });
      ontoast(t("{pasta}: tudo excluído.", { pasta: label }));
    }, true);
  };
  const close = () => {
    if (!busy) onclose();
  };
</script>

{#snippet problem()}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if busy}<p class="busy" role="status">{t("Aguarde…")}</p>{/if}
{/snippet}

{#if step === "menu"}
  <ContextMenu x={at.x} y={at.y} {items} maxX={window.innerWidth} onclose={menuClosed} />
{:else if step === "create" || step === "rename"}
  {@const title = step === "rename" ? t("Renomear {pasta}", { pasta: label }) : folder ? t("Nova pasta em {pasta}", { pasta: label }) : t("Nova pasta")}
  <Modal label={title} width={400} onclose={close}>
    <h2>{title}</h2>
    <form onsubmit={save}>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="input" bind:value={name} maxlength="100" aria-label={t("Nome da pasta")} placeholder={t("Nome da pasta")}
        disabled={busy} autofocus oninput={() => (error = "")} />
      {@render problem()}
      <div class="actions">
        <button type="button" class="btn" disabled={busy} onclick={close}>{t("Cancelar")}</button>
        <button class="btn btn-primary" disabled={busy}>{step === "rename" ? t("Renomear") : t("Criar")}</button>
      </div>
    </form>
  </Modal>
{:else if step === "delete"}
  <ConfirmDialog
    title={t("Excluir {pasta}?", { pasta: label })}
    message={gmail
      ? t("No Gmail, a pasta é um marcador: só ele sai, e as mensagens continuam em Todos os e-mails.")
      : t("As mensagens que estão nela vão para a Lixeira.")}
    confirmLabel={t("Excluir pasta")}
    onclose={close}
    onconfirm={remove}
  >
    {@render problem()}
  </ConfirmDialog>
{:else}
  <ConfirmDialog
    title={t("Esvaziar {pasta}?", { pasta: label })}
    message={!seen
      ? error ? "" : t("Contando as mensagens…")
      : !seen.count
        ? t("Não há mensagens nesta pasta.")
        : seen.count === 1
          ? t("{n} mensagem será excluída para sempre, também no servidor. Não dá para desfazer.", { n: seen.count })
          : t("{n} mensagens serão excluídas para sempre, também no servidor. Não dá para desfazer.", { n: seen.count })}
    confirmLabel={seen && !seen.count ? t("Fechar") : t("Esvaziar")}
    danger={!!seen?.count}
    disabled={!seen || busy}
    onclose={close}
    onconfirm={empty}
  >
    {@render problem()}
  </ConfirmDialog>
{/if}

<style>
  h2 {
    margin: 0 0 12px;
    font-size: 18px;
    font-weight: 600;
  }
  .input {
    width: 100%;
  }
  .error {
    margin: 10px 0;
    color: var(--danger);
    font-size: 13px;
  }
  .busy {
    margin: 10px 0;
    color: var(--text-muted);
    font-size: 13px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
</style>
