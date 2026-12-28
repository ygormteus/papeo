<script lang="ts">
  import { getWindowLock } from "./windowLock";
  import { ListPlus } from "@lucide/svelte";
  import { lazy } from "../lazy.svelte";
  import type { ServiceView } from "../api";
  import { t } from "../i18n.svelte";
  import type { Origin, Phase } from "./records";
  let {
    service,
    origin,
    title,
    person,
    initial,
  }: {
    service: ServiceView;
    origin: Origin;
    title: string;
    person?: string;
    initial?: Phase;
  } = $props();
  let open = $state(false);
  const locked = getWindowLock();
  const allowed = $derived(service.inMode && !locked());
  $effect(() => {
    if (!allowed) open = false;
  });
  const editor = lazy(() => import("./FollowEditor.svelte"), false);
</script>

<button
  class="icon-btn"
  type="button"
  aria-label={t("Criar pendência")}
  title={t("Criar pendência")}
  disabled={!allowed}
  onclick={() => (open = allowed)}><ListPlus size={17} /></button
>
{#if open && allowed}
  {#key JSON.stringify([service.id, service.session, origin])}
    <editor.component {service} {origin} {title} {person} {initial} onclose={() => (open = false)} />
  {/key}
{/if}
