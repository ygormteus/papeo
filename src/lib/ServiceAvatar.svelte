<script lang="ts">
  import { Globe, Hash, Headphones, Mail, MessageCircle, MessagesSquare, Send, Users } from "@lucide/svelte";
  import { destination } from "./social";
  import { serviceColor, type ServiceView } from "./api";

  let {
    service,
    size = 22,
    dimmed = false,
  }: { service: Pick<ServiceView, "kind" | "color" | "emoji"> & { url?: string }; size?: number; dimmed?: boolean } = $props();

  const preset = $derived(service.kind === "custom" && service.url ? destination({ kind: service.kind, url: service.url }) : undefined);
  const Icon = $derived(
    service.kind === "whatsapp"
      ? MessageCircle
      : service.kind === "telegram"
        ? Send
        : service.kind === "discord"
          ? Headphones
          : service.kind === "gmail" || service.kind === "outlook" || service.kind === "email"
            ? Mail
            : service.kind === "slack"
              ? Hash
              : service.kind === "teams"
                ? Users
                : service.kind === "nextcloud"
                  ? MessagesSquare
                  : Globe,
  );
</script>

<span
  class="avatar"
  class:dimmed
  style:--c={service.color ?? preset?.color ?? serviceColor(service)}
  style:width="{size}px"
  style:height="{size}px"
  aria-hidden="true"
>
  {#if service.emoji || preset}
    <span class="emoji" style:font-size="{Math.round(size * 0.6)}px">{service.emoji || preset?.mark}</span>
  {:else}
    <Icon size={Math.round(size * 0.58)} strokeWidth={2.4} />
  {/if}
</span>

<style>
  .avatar {
    display: inline-grid;
    place-items: center;
    flex: none;
    border-radius: 30%;
    background: var(--c);
    color: #fff;
    overflow: hidden;
  }

  .emoji {
    line-height: 1;
    font-weight: 650;
    font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", var(--font);
  }

  .dimmed {
    filter: grayscale(1);
    opacity: 0.55;
  }
</style>
