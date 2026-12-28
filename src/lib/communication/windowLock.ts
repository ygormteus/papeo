import { createContext } from "svelte";

// A janela pode permanecer montada durante o PIN para conservar o rascunho.
// Acesso transitório (assistente, seleções e confirmações) não sobrevive ao PIN.
export const [getWindowLock, provideWindowLock] = createContext<() => boolean>();
