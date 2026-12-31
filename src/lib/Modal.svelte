<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    onclose,
    label,
    width = 440,
    top = false,
    flush = false,
    children,
  }: {
    onclose: () => void;
    label: string;
    width?: number;
    top?: boolean;
    /** Sem o espaçamento interno: o conteúdo cuida do próprio layout. */
    flush?: boolean;
    children: Snippet;
  } = $props();

  let dialog: HTMLDialogElement;
  // Lido antes de o conteúdo pegar o foco: é para onde ele volta.
  const opener = document.activeElement;

  // Algumas webviews deslocam o foco para a barra do navegador ou o body
  // nas bordas de um diálogo. Nos demais controles o Tab continua nativo.
  function wrapTab(e: KeyboardEvent) {
    if (e.key !== "Tab" || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey ||
      !(e.target instanceof Element) || e.target.closest("dialog") !== dialog) return;
    const targets = dialog.querySelectorAll<HTMLElement>(
      'a[href],button,input,textarea,select,summary,iframe,[tabindex],[contenteditable="true"]',
    );
    const stop = (fromEnd: boolean) => {
      for (let n = 0; n < targets.length; n++) {
        const el = targets[fromEnd ? targets.length - 1 - n : n];
        if (el.tabIndex < 0 || el.matches(":disabled") || el.closest("[inert]") ||
            el.closest("dialog") !== dialog || !el.getClientRects().length || getComputedStyle(el).visibility !== "visible") continue;
        if (el instanceof HTMLInputElement && el.type === "radio" && el.name && !el.checked) {
          const radios = [...dialog.querySelectorAll<HTMLInputElement>('input[type="radio"]')].filter((r) =>
            r.name === el.name && r.form === el.form && !r.disabled && r.getClientRects().length);
          if (radios.some((r) => r.checked)) continue;
        }
        return el;
      }
    };
    const boundary = stop(!e.shiftKey);
    if (!boundary || document.activeElement === boundary || document.activeElement === dialog) {
      e.preventDefault();
      stop(e.shiftKey)?.focus();
    }
  }

  $effect(() => {
    dialog.showModal();
    dialog.addEventListener("keydown",wrapTab);
    return () => {
      dialog.removeEventListener("keydown",wrapTab);
      dialog.close();
      // O Svelte tira o diálogo da página e o foco cairia no body. Se quem
      // fechou já levou o foco a outro lugar, fica lá.
      const now = document.activeElement;
      if (opener instanceof HTMLElement && opener.isConnected && (!now || now === document.body || !now.isConnected))
        opener.focus({ preventScroll: true });
    };
  });
</script>

<!-- O <dialog> nativo mantém o fundo inerte e trata Esc. -->
<dialog
  bind:this={dialog}
  class:top
  class:flush
  aria-label={label}
  style:width="min({width}px, calc(100vw - 32px))"
  oncancel={(e) => {
    e.preventDefault();
    onclose();
  }}
  onclick={(e) => {
    if (e.target === dialog) onclose();
  }}
>
  <div class="body">
    {@render children()}
  </div>
</dialog>

<style>
  dialog {
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: var(--bg);
    color: var(--text);
    box-shadow: var(--shadow-pop);
  }

  dialog.top {
    margin-top: 14vh;
  }

  dialog::backdrop {
    background: rgb(0 0 0 / 0.32);
  }

  /* Abertura: só opacidade e escala (a placa de vídeo faz, sem recalcular
     layout). Com "reduzir movimento", o app.css desliga as animações. */
  dialog[open] {
    animation: modal-in 0.2s cubic-bezier(0.2, 0.9, 0.3, 1);
  }

  dialog[open]::backdrop {
    animation: backdrop-in 0.2s ease-out;
  }

  @keyframes modal-in {
    from {
      opacity: 0;
      transform: translateY(6px) scale(0.97);
    }
  }

  @keyframes backdrop-in {
    from {
      opacity: 0;
    }
  }

  .body {
    padding: 22px;
  }

  .top .body,
  .flush .body {
    padding: 0;
  }

  dialog.flush {
    overflow: hidden;
  }
</style>
