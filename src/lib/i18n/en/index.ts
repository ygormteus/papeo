// Catálogo inglês da interface (spec 20): português → inglês, um arquivo
// por área. A mesma frase em duas áreas precisa da mesma tradução
// (`tests/i18n.test.mjs`).

import communication from "./communication";
import files from "./files";
import home from "./home";
import mail from "./mail";
import pdf from "./pdf";
import settings from "./settings";
import sheet from "./sheet";
import shell from "./shell";
import tasks from "./tasks";
import whatsapp from "./whatsapp";
import writer from "./writer";

export const en: Record<string, string> = Object.assign({}, communication, files, home, mail, pdf, settings, sheet, shell, tasks, whatsapp, writer);
