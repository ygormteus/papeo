// Pedido de senha de PDF (spec 46): um diálogo por vez, com o campo
// focado, Enter confirma e Esc cancela (R27). A senha só passa pela memória
// da página até o comando; o que foi digitado some ao bloquear o app (R24).

export interface PasswordAskOptions {
  title: string;
  /** Frase acima do campo (nome do arquivo, o que a senha libera). */
  message: string;
  /** Rótulo do campo. */
  label: string;
  /** Texto do botão de confirmar. */
  confirm: string;
  /** Erro já conhecido (senha errada na tentativa anterior). */
  error?: string;
  /** Confere a senha: o erro a mostrar, ou `null` quando aceitou. Uma
   *  tentativa por vez (R3). */
  check: (password: string) => Promise<string | null>;
}

interface Pending extends PasswordAskOptions {
  done: (ok: boolean) => void;
}

class PasswordAsk {
  current = $state.raw<Pending | null>(null);
  /** Muda a cada bloqueio: o diálogo apaga o que foi digitado. */
  wipe = $state(0);

  /** Abre o diálogo; `true` se a senha foi aceita, `false` se cancelou. */
  ask(options: PasswordAskOptions): Promise<boolean> {
    this.current?.done(false);
    return new Promise((resolve) => {
      const pending: Pending = {
        ...options,
        done: (ok) => {
          if (this.current === pending) this.current = null;
          resolve(ok);
        },
      };
      this.current = pending;
    });
  }

  /** O app bloqueou (R24): o digitado some. Com `close` (janela principal
   *  e tela Documentos, que continuam à vista atrás do bloqueio), o pedido
   *  também fecha, sem deixar o nome do arquivo na tela. A janela do leitor,
   *  escondida, mantém o pedido (cancelar fecharia o documento). */
  clear(close = false) {
    this.wipe++;
    if (close) this.current?.done(false);
  }
}

export const passwordAsk = new PasswordAsk();
