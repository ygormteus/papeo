// Atalhos que existem no app (spec 75, R3), para a lista da tecla "?".
// Mudou uma tecla em `App.svelte`, `MailReader.svelte` ou `menu.rs`: mude aqui.
import { tk } from "./i18n.svelte";

export interface Shortcut {
  label: string;
  /** Combinações, cada uma com as teclas a apertar juntas; `mod` vira ⌘ ou
   * Ctrl, `alt` vira ⌥ e `shift` vira ⇧. */
  keys: string[][];
  /** Só com o recurso ligado. */
  needs?: "lock" | "modes" | "mac";
}
export interface ShortcutGroup {
  title: string;
  items: Shortcut[];
}

export const SHORTCUTS: ShortcutGroup[] = [
  {
    title: tk("No Papeo"),
    items: [
      { label: tk("Buscar contas, conversas e opções"), keys: [["mod", "K"]] },
      { label: tk("Pesquisar em tudo"), keys: [["mod", "shift", "F"]] },
      { label: tk("Ir para o Início"), keys: [["mod", "0"]] },
      { label: tk("Ir para a conta 1 a 9"), keys: [["mod", "1…9"]] },
      { label: tk("Recarregar serviço"), keys: [["mod", "R"]], needs: "mac" },
      { label: tk("Adicionar serviço"), keys: [["mod", "N"]] },
      { label: tk("Tarefas e anotações da conversa"), keys: [["mod", "shift", "N"]] },
      { label: tk("Alternar trabalho e pessoal"), keys: [["mod", "shift", "M"]], needs: "modes" },
      { label: tk("Ir para outro painel da tela dividida"), keys: [["mod", "alt", "←↑↓→"]] },
      { label: tk("Configurações"), keys: [["mod", ","]] },
      { label: tk("Bloquear agora"), keys: [["mod", "L"]], needs: "lock" },
      { label: tk("Aumentar ou diminuir o zoom"), keys: [["mod", "+"], ["mod", "−"]] },
      { label: tk("Zoom em 100%"), keys: [["mod", "shift", "0"]] },
    ],
  },
  {
    title: tk("No leitor de e-mail"),
    items: [
      { label: tk("Próxima ou anterior na lista"), keys: [["J"], ["K"], ["↓"], ["↑"]] },
      { label: tk("Rolar a mensagem"), keys: [["Espaço"], ["shift", "Espaço"]] },
      { label: tk("Pesquisar"), keys: [["/"]] },
      { label: tk("Responder"), keys: [["R"]] },
      { label: tk("Responder a todos"), keys: [["A"]] },
      { label: tk("Encaminhar"), keys: [["F"]] },
      { label: tk("Arquivar"), keys: [["E"]] },
      { label: tk("Excluir"), keys: [["#"], ["Delete"]] },
      { label: tk("Pôr ou tirar a estrela"), keys: [["S"]] },
      { label: tk("Marcar como não lida"), keys: [["U"]] },
      { label: tk("Selecionar todas"), keys: [["mod", "A"]] },
      { label: tk("Desfazer a seleção"), keys: [["Esc"]] },
      { label: tk("Imprimir a mensagem"), keys: [["mod", "P"]] },
      { label: tk("Esta lista"), keys: [["?"]] },
    ],
  },
  {
    title: tk("Ao escrever um e-mail"),
    items: [
      { label: tk("Enviar"), keys: [["mod", "Enter"]] },
      { label: tk("Negrito, itálico e sublinhado"), keys: [["mod", "B"], ["mod", "I"], ["mod", "U"]] },
      { label: tk("Criar um link"), keys: [["mod", "K"]] },
    ],
  },
];

/** Tecla como aparece no teclado do sistema em uso (R2). */
export function keyLabel(key: string, mac: boolean): string {
  if (key === "mod") return mac ? "⌘" : "Ctrl";
  if (key === "alt") return mac ? "⌥" : "Alt";
  if (key === "shift") return mac ? "⇧" : "Shift";
  return key;
}
