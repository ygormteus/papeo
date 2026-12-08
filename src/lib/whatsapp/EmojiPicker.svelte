<script lang="ts">
  import { t } from "../i18n.svelte";

  let { onpick, onclose }: { onpick: (emoji: string) => void; onclose: () => void } = $props();

  type Category = { id: string; label: () => string; icon: string; emojis: string[] };

  const split = (s: string) => s.split(/\s+/).filter(Boolean);

  const CATEGORIES: Category[] = [
    {
      id: "faces",
      label: () => t("Rostos"),
      icon: "😀",
      emojis: split(
        "😀 😃 😄 😁 😆 😅 😂 🤣 😊 😇 🙂 🙃 😉 😌 😍 🥰 😘 😗 😙 😚 😋 😛 😜 🤪 😝 🤑 🤗 🤭 🤫 🤔 🤐 😐 😑 😶 😏 😒 🙄 😬 😮‍💨 😌 😔 😪 😴 😷 🤒 🤕 🤢 🤮 🥵 🥶 😵 🤯 🤠 🥳 😎 🤓 🧐 😕 😟 🙁 😮 😯 😲 😳 🥺 😦 😧 😨 😰 😥 😢 😭 😱 😖 😣 😞 😓 😩 😫 🥱 😤 😡 😠 🤬 😈 👿 💀 💩 🤡 👻 👽 🤖",
      ),
    },
    {
      id: "gestures",
      label: () => t("Gestos e pessoas"),
      icon: "👍",
      emojis: split(
        "👍 👎 👌 🤌 ✌️ 🤞 🤟 🤘 🤙 👈 👉 👆 👇 ☝️ ✋ 🤚 🖐️ 🖖 👋 🤝 🙏 👏 🙌 👐 🤲 💪 🦾 ✍️ 🤳 💅 👀 👁️ 👂 👃 👄 🦷 👶 🧒 👦 👧 🧑 👨 👩 🧓 👴 👵 🙋 🙆 🙅 🤷 🤦 💁 🙇",
      ),
    },
    {
      id: "hearts",
      label: () => t("Corações"),
      icon: "❤️",
      emojis: split(
        "❤️ 🧡 💛 💚 💙 💜 🖤 🤍 🤎 💔 ❣️ 💕 💞 💓 💗 💖 💘 💝 💟 💋 💌 💯 💢 💥 💫 💦 💨 💤 ✨ 🌟 ⭐ 🔥 🎉 🎊",
      ),
    },
    {
      id: "nature",
      label: () => t("Animais e natureza"),
      icon: "🐶",
      emojis: split(
        "🐶 🐱 🐭 🐹 🐰 🦊 🐻 🐼 🐨 🐯 🦁 🐮 🐷 🐸 🐵 🙈 🙉 🙊 🐔 🐧 🐦 🐤 🦆 🦅 🦉 🐺 🐴 🦄 🐝 🐛 🦋 🐌 🐞 🐢 🐍 🐙 🐠 🐬 🐳 🦈 🌸 🌹 🌻 🌷 🌲 🌳 🌴 🍀 🍁 🌈 ☀️ 🌙 ☁️ ⛄ 🌊",
      ),
    },
    {
      id: "food",
      label: () => t("Comida"),
      icon: "🍕",
      emojis: split(
        "🍎 🍐 🍊 🍋 🍌 🍉 🍇 🍓 🍒 🍑 🥭 🍍 🥥 🥝 🍅 🥑 🍆 🥕 🌽 🌶️ 🥔 🍞 🧀 🥚 🥓 🥩 🍗 🍔 🍟 🌭 🍕 🌮 🌯 🥗 🍝 🍜 🍣 🍤 🍚 🍰 🎂 🍫 🍬 🍭 🍩 🍪 🍦 ☕ 🍵 🥤 🍺 🍻 🍷 🥂 🍸",
      ),
    },
    {
      id: "activities",
      label: () => t("Atividades e viagens"),
      icon: "⚽",
      emojis: split(
        "⚽ 🏀 🏈 ⚾ 🎾 🏐 🏉 🎱 🏓 🥊 🎯 🎮 🎲 🎸 🎹 🎤 🎧 🎬 🎨 🏆 🥇 🥈 🥉 🚗 🚕 🚌 🚓 🚑 🚒 🏍️ 🚲 ✈️ 🚀 🚁 🚢 ⛵ 🚂 🏠 🏢 🏥 🏫 ⛪ 🗽 🏖️ 🏝️ ⛰️ 🌋 🎡 🎢 🗺️ 🧳",
      ),
    },
    {
      id: "objects",
      label: () => t("Objetos"),
      icon: "💡",
      emojis: split(
        "⌚ 📱 💻 ⌨️ 🖥️ 🖨️ 📷 📹 📺 📻 ⏰ 🔋 🔌 💡 🔦 💰 💳 💎 🔧 🔨 ⚙️ 🔒 🔓 🔑 📦 📫 ✉️ 📝 📄 📋 📅 📌 📎 ✂️ 📚 📖 📰 🔍 🔔 🎁 🎈 🧸 💊 💉 🩺 🧼 🛒 🧹 🚪 🛏️ 🚿",
      ),
    },
    {
      id: "symbols",
      label: () => t("Símbolos"),
      icon: "✅",
      emojis: split(
        "✅ ❌ ❎ ⭕ ❗ ❓ ❕ ❔ ‼️ ⁉️ ⚠️ 🚫 ⛔ ✔️ ➕ ➖ ➗ ✖️ ♻️ ➡️ ⬅️ ⬆️ ⬇️ ↗️ ↘️ 🔄 🔁 ▶️ ⏸️ ⏹️ ⏩ ⏪ 🔼 🔽 ℹ️ 🆗 🆕 🆒 🔴 🟠 🟡 🟢 🔵 🟣 ⚫ ⚪ ©️ ®️ ™️ #️⃣",
      ),
    },
  ];

  let root: HTMLDivElement;
  let active = $state(0);
  // Remove duplicatas acidentais dentro da categoria.
  let emojis = $derived([...new Set(CATEGORIES[active].emojis)]);

  function emojiButtons(): HTMLButtonElement[] {
    return [...root.querySelectorAll<HTMLButtonElement>(".grid button")];
  }

  $effect(() => {
    emojiButtons()[0]?.focus();
    const away = (e: PointerEvent) => {
      const target = e.target as Element | null;
      if (root.contains(target as Node)) return;
      if (target?.closest?.("[data-emoji-toggle]")) return;
      onclose();
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });

  function select(i: number) {
    active = i;
    // Espera o DOM da nova categoria antes de focar o primeiro emoji.
    queueMicrotask(() => requestAnimationFrame(() => emojiButtons()[0]?.focus()));
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
      return;
    }
    const buttons = emojiButtons();
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (i < 0) return;
    let next = -1;
    if (e.key === "ArrowRight") next = i + 1;
    else if (e.key === "ArrowLeft") next = i - 1;
    else if (e.key === "ArrowDown") next = i + 8;
    else if (e.key === "ArrowUp") next = i - 8;
    if (next < 0 || next >= buttons.length) return;
    e.preventDefault();
    buttons[next].focus();
  }
</script>

<div class="picker" role="dialog" tabindex="-1" aria-label={t("Emojis")} bind:this={root} onkeydown={keydown}>
  <div class="tabs">
    {#each CATEGORIES as c, i (c.id)}
      <button
        type="button"
        class="tab"
        aria-pressed={i === active}
        title={c.label()}
        aria-label={c.label()}
        onclick={() => select(i)}
      >
        {c.icon}
      </button>
    {/each}
  </div>
  <div class="grid">
    {#each emojis as emoji (emoji)}
      <button type="button" class="emoji" aria-label={emoji} onclick={() => onpick(emoji)}>
        {emoji}
      </button>
    {/each}
  </div>
</div>

<style>
  .picker {
    position: absolute;
    bottom: 100%;
    left: 0;
    z-index: 40;
    display: flex;
    flex-direction: column;
    width: 300px;
    max-width: calc(100vw - 32px);
    max-height: 300px;
    margin-bottom: 6px;
    padding: 6px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
  }

  .tabs {
    display: flex;
    flex-shrink: 0;
    gap: 2px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--border);
  }

  .tab,
  .emoji {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 8px;
    background: transparent;
    line-height: 1;
    cursor: pointer;
  }

  .tab {
    flex: 1;
    height: 30px;
    font-size: 16px;
    opacity: 0.6;
  }

  .tab[aria-pressed="true"] {
    background: var(--bg-subtle);
    box-shadow: inset 0 -2px 0 var(--accent);
    opacity: 1;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, 32px);
    justify-content: center;
    gap: 2px;
    min-height: 0;
    padding-top: 6px;
    overflow-y: auto;
  }

  .emoji {
    width: 32px;
    height: 32px;
    font-size: 20px;
  }

  .tab:hover,
  .emoji:hover,
  .tab:focus-visible,
  .emoji:focus-visible {
    background: var(--bg-hover);
    opacity: 1;
    outline: none;
  }

  .tab:focus-visible,
  .emoji:focus-visible {
    box-shadow: 0 0 0 2px var(--accent);
  }
</style>
