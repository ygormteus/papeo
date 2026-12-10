<script lang="ts">
  // Transcrição local de áudio (spec 58, R1 a R3): os modelos, o download
  // pedido pela pessoa e o modelo instalado.
  import { onMount } from "svelte";
  import { t, tk } from "../i18n.svelte";
  import { api, errorMessage, formatBytes, onSpeech, type SpeechState } from "../api";
  import { AudioLines } from "@lucide/svelte";

  const NAMES: Record<string, string> = { base: tk("Rápido"), small: tk("Preciso") };
  const ABOUT: Record<string, string> = {
    base: tk("Transcreve mais depressa e erra mais palavras."),
    small: tk("Leva cerca de três vezes mais tempo e erra menos."),
  };

  let speech = $state<SpeechState | null>(null);
  let message = $state("");
  let acting = $state(false);

  onMount(() => {
    let gone = false;
    let off = () => {};
    void api
      .speechState()
      .then((s) => {
        if (!gone) speech = s;
      })
      .catch((err) => (message = errorMessage(err)));
    void onSpeech((s) => (speech = s)).then((un) => (gone ? un() : (off = un)));
    return () => {
      gone = true;
      off();
    };
  });

  async function act(action: () => Promise<void>) {
    if (acting) return;
    acting = true;
    message = "";
    try {
      await action();
      speech = await api.speechState();
    } catch (err) {
      message = errorMessage(err);
    } finally {
      acting = false;
    }
  }

  const name = (id: string) => (NAMES[id] ? t(NAMES[id]) : id);
  const percent = (done: number, total: number) => (total ? Math.min(100, Math.floor((done / total) * 100)) : 0);
</script>

<section class="card sset" aria-labelledby="s-speech">
  <h2 id="s-speech"><AudioLines size={18} /> {t("Transcrição de áudio")}</h2>
  <div class="row stack">
    <div class="text">
      <span class="label">{t("Modelo de transcrição")}</span>
      <span class="hint">
        {t("Transforma em texto as mensagens de voz do leitor do WhatsApp, neste computador: o áudio e o texto não saem daqui. O modelo é baixado uma vez de huggingface.co (que vê o seu endereço IP), só quando você clica em baixar.")}
      </span>
    </div>
    {#if speech}
      <ul class="models">
        {#each speech.models as m (m.id)}
          {@const installed = speech.installed === m.id}
          {@const loading = speech.download?.model === m.id ? speech.download : null}
          {@const stopped = speech.partial?.model === m.id ? speech.partial : null}
          <li class="model" class:installed>
            <div class="model-text">
              <span class="model-name">
                <span>{name(m.id)}</span>
                {#if installed}<span class="badge">{t("Instalado")}</span>{/if}
              </span>
              <span class="hint">
                {ABOUT[m.id] ? t(ABOUT[m.id]) : ""}
                {t("Download de {tamanho}; usa cerca de {memoria} de memória enquanto transcreve.", { tamanho: formatBytes(m.bytes), memoria: formatBytes(m.memory) })}
              </span>
              {#if loading}
                <progress class="bar" max={loading.total || 1} value={loading.done} aria-label={t("Download do modelo {nome}", { nome: name(m.id) })}></progress>
                <span class="hint" role="status">
                  {t("Baixando: {feito} de {total} ({porcento}%)", { feito: formatBytes(loading.done), total: formatBytes(loading.total), porcento: percent(loading.done, loading.total) })}
                </span>
              {:else if stopped}
                <span class="hint" role="status">
                  {t("O download parou em {feito} de {total}.", { feito: formatBytes(stopped.done), total: formatBytes(stopped.total) })}
                </span>
              {/if}
            </div>
            <div class="model-actions">
              {#if loading}
                <button class="btn" onclick={() => act(api.speechDownloadCancel)} disabled={acting}>{t("Cancelar")}</button>
              {:else if installed}
                <button class="btn" onclick={() => act(api.speechRemove)} disabled={acting || speech.busy}>{t("Apagar o modelo")}</button>
              {:else if stopped}
                <button class="btn btn-primary" onclick={() => act(() => api.speechDownload(m.id))} disabled={acting}>{t("Continuar")}</button>
                <button class="btn" onclick={() => act(api.speechDownloadCancel)} disabled={acting}>{t("Descartar")}</button>
              {:else}
                <button class="btn" onclick={() => act(() => api.speechDownload(m.id))} disabled={acting || !!speech.download}>
                  {t("Baixar")}
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
      {#if speech.installed}
        <p class="hint tip">{t("Só um modelo fica instalado: baixar o outro substitui este quando o download termina. Apagar o modelo não apaga as transcrições já feitas.")}</p>
      {/if}
    {/if}
    {#if speech?.error || message}
      <p class="message" role="alert">{message || speech?.error}</p>
    {/if}
    <p class="hint tip">
      {t("Para transcrever, abra o menu de uma mensagem de voz no leitor do WhatsApp e escolha \"Transcrever\". O texto pode ter erros: confira com o áudio o que for importante.")}
    </p>
  </div>
</section>

<style>
  .models {
    display: grid;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .model {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 14px;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
  }

  .model.installed {
    border-color: var(--accent);
  }

  .model-text {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1 1 260px;
    min-width: 0;
  }

  .model-name {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-weight: 500;
  }

  .model-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .badge {
    padding: 1px 6px;
    border-radius: 6px;
    background: var(--bg-hover);
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 500;
  }

  .bar {
    width: 100%;
    height: 6px;
    accent-color: var(--accent);
  }

  .tip,
  .message {
    margin: 0;
  }

  .message {
    color: var(--danger);
    font-size: 13px;
  }
</style>
