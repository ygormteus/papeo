// Códigos de erro do backend de planilhas → mensagem no idioma (spec 35, R22, R24).
import type { SheetCell } from "../api";
import { t } from "../i18n.svelte";
import { cellLabel } from "./data";

/** Motivo do `#DESPEJAR!` de uma matriz dinâmica (spec 45, R6, R8, R23). */
export function spillWhy(s: NonNullable<SheetCell["spill"]>): string {
  const celula = s.at ? cellLabel(s.at[0], s.at[1]) : "";
  switch (s.why) {
    case "cell":
      return t("Matriz dinâmica sem espaço: a célula {celula} está ocupada.", { celula });
    case "merge":
      return t("Matriz dinâmica sem espaço: há células mescladas em {celula}.", { celula });
    case "edge":
      return t("Matriz dinâmica sem espaço: o resultado passaria do fim da planilha.");
    default:
      return t("Matriz dinâmica grande demais: o resultado passa de 1 milhão de células.");
  }
}

/** `blocked.table`, `badFormula:5`, `io:texto`… → frase para a pessoa. */
export function sheetError(err: unknown): string {
  const raw = typeof err === "string" ? err : err instanceof Error ? err.message : "";
  const cut = raw.indexOf(":");
  const code = cut < 0 ? raw : raw.slice(0, cut);
  const arg = cut < 0 ? "" : raw.slice(cut + 1);
  switch (code) {
    case "blocked.array":
      return t("Esta alteração atingiria parte de uma fórmula de matriz. Mude a matriz inteira.");
    case "blocked.table":
      return t("Esta alteração atingiria uma tabela do arquivo, e o Papeo não sabe ajustá-la.");
    case "blocked.edge":
      return t("Não há mais espaço: a alteração passaria do limite de linhas ou colunas da planilha.");
    case "blocked.merge":
      return t("Há células mescladas no caminho. Desfaça a mescla ou escolha outra área.");
    case "blocked.lastSheet":
      return t("A pasta precisa ter pelo menos uma aba.");
    case "blocked.spill":
      return t("Esta célula faz parte de uma matriz dinâmica. Edite a fórmula na célula de origem.");
    case "badName":
      return t("Nome de aba inválido. Use até 31 caracteres, sem barra invertida nem : / ? * [ ].");
    case "nameTaken":
      return t("Já existe uma aba com esse nome.");
    case "badFormula":
      return arg ? t("Fórmula inválida (posição {pos}).", { pos: arg }) : t("Fórmula inválida.");
    case "tooLong":
      return t("O texto é longo demais para uma célula.");
    case "outOfRange":
      return t("Fora dos limites da planilha.");
    case "tooLarge":
      return t("A área é grande demais para esta operação.");
    case "corrupt":
      return t("O arquivo está corrompido ou não pôde ser lido.");
    case "encrypted":
      return t("O arquivo é protegido por senha, e o Papeo ainda não abre arquivos assim.");
    case "encryptedUnsupported":
      return t("O PDF usa uma proteção por senha que o Papeo não abre.");
    case "notSheet":
      return t("Este arquivo não é uma planilha .xlsx ou .csv.");
    case "notPdf":
      return t("Este arquivo não é um PDF.");
    case "pdfTooLarge":
      return t("O PDF passa de 500 MB ou pede memória demais para abrir.");
    case "mergeFew":
      return t("Escolha pelo menos dois PDFs para juntar.");
    case "mergeMany":
      return t("Escolha até 64 PDFs de uma vez.");
    case "mergeExpired":
      return t("O pedido de senha foi cancelado. Escolha os PDFs de novo.");
    case "permCopy":
    case "permAssemble":
      return t("O autor de um dos PDFs não permite copiar ou montar páginas. O Papeo não junta esse arquivo.");
    case "editUnsupported":
    case "editVerify":
      return t("Um dos PDFs tem a estrutura fora do padrão e não pode ser juntado.");
    case "notDocument":
      return t("O Papeo abre planilhas .xlsx ou .csv, documentos .docx e PDFs.");
    case "notDocx":
      return t("Este arquivo não é um documento .docx.");
    case "oldWord":
      return t("Formato antigo do Word: salve como .docx no Word para abrir no Papeo.");
    case "macro":
      return t("Documentos com macros (.docm, .dotm) não abrem no Papeo, para sua segurança.");
    case "badEdit":
      return t("Não foi possível guardar esta alteração no documento.");
    case "changedOnDisk":
      return t("O arquivo foi alterado fora do Papeo depois de aberto.");
    case "notImage":
      return t("A imagem precisa ser PNG, JPEG ou GIF.");
    case "imageTooLarge":
      return t("A imagem passa de 20 MB.");
    case "badLink":
      return t("O Papeo só abre links da web (http, https) e de e-mail (mailto).");
    case "badImage":
      return t("A imagem não está mais no documento.");
    case "readOnly":
      return t("O documento está aberto só para leitura.");
    case "pdfFont":
      return arg ? t("A fonte {fonte} não pôde ir para o PDF.", { fonte: arg }) : t("Uma fonte do documento não pôde ir para o PDF.");
    case "notXlsx":
      return t("Este arquivo não é uma planilha .xlsx.");
    case "locked":
      return t("O Papeo está bloqueado. Desbloqueie para continuar.");
    case "exists":
      return t("Já existe um arquivo com esse nome. Escolha outro.");
    case "io":
      return arg ? t("Erro ao acessar o arquivo: {erro}", { erro: arg }) : t("Erro ao acessar o arquivo.");
    default:
      return t("Não foi possível concluir a operação.");
  }
}
