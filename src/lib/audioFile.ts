// Arquivo que pode ser transcrito (spec 59, R3): pelo nome ou pelo tipo
// declarado. É só para oferecer o botão; o formato de verdade é
// reconhecido pelo conteúdo, no backend.

const AUDIO_NAME = /\.(mp3|m4a|aac|wav|ogg|oga|opus)$/i;

export function isAudioFile(name: string, mime?: string | null): boolean {
  const type = (mime ?? "").trim().toLowerCase();
  if (type.startsWith("audio/")) return true;
  // Tipo declarado de outra coisa: o nome não basta.
  if (/^(video|image|text)\//.test(type)) return false;
  return AUDIO_NAME.test(name.trim());
}
