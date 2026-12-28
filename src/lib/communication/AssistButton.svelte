<script lang="ts">
  import { getWindowLock } from "./windowLock";
  import { Sparkles } from "@lucide/svelte";
  import { lazy } from "../lazy.svelte";
  import { t } from "../i18n.svelte";
  import type { ServiceView } from "../api";
  import { fingerprint, type Origin } from "./records";
  import { recentText, MAX_INPUT } from "./assist";
  let {
    service,
    origin,
    source,
    insert,
  }: {
    service: ServiceView;
    origin: Origin;
    source: () => string | Parameters<typeof recentText>[0];
    insert?: (value: string) => void;
  } = $props();
  const locked = getWindowLock();
  const allowed = $derived(service.inMode && !locked());
  const modal = lazy(() => import("./Assistant.svelte"), false);
  let selection = $state<{ key: string; text: string } | null>(null);
  const key = $derived(fingerprint(service) + "|" + JSON.stringify(origin));
  function open() {
    if (!allowed) return;
    const buffer = source();
    const text =
      typeof buffer === "string" ? buffer.slice(0, MAX_INPUT) : recentText(buffer, t("Eu"), t("Participante"));
    selection = { key, text };
  }
  $effect(() => {
    if (!allowed || (selection && selection.key !== key)) selection = null;
  });
</script>

<button
  class="icon-btn"
  type="button"
  disabled={!allowed}
  onclick={open}
  title={t("Assistente local")}
  aria-label={t("Assistente local")}><Sparkles size={16} /></button
>
{#if allowed && selection && selection.key === key}
  <modal.component {service} {origin} {insert} initial={selection.text} onclose={() => (selection = null)} />
{/if}
