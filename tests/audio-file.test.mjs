// Quais arquivos ganham "Transcrever" (spec 59, R3).
// `src/lib/audioFile.ts`: `pnpm test`.
const { isAudioFile } = await import("../src/lib/audioFile.ts");

let failed = 0;
const check = (ok, name) => {
  if (!ok) {
    failed += 1;
    console.error(`falhou: ${name}`);
  }
};

for (const name of ["voz.mp3", "Gravação 12.M4A", "a.aac", "reuniao.wav", "nota.ogg", "nota.oga", "nota.opus", " com espaço.mp3 "]) {
  check(isAudioFile(name, ""), `pelo nome: ${name}`);
  check(isAudioFile(name, "application/octet-stream"), `tipo genérico: ${name}`);
}
check(isAudioFile("sem-extensao", "audio/mpeg"), "pelo tipo declarado");
check(isAudioFile("x.bin", "Audio/MP4"), "tipo em maiúsculas");
check(isAudioFile("Talk recording.mp3", null), "tipo ausente");
for (const [name, mime] of [
  ["contrato.pdf", "application/pdf"],
  ["foto.jpg", "image/jpeg"],
  ["video.mp4", "video/mp4"],
  ["planilha.xlsx", ""],
  ["mp3", ""],
  ["musica.mp3.exe", ""],
  ["clipe.ogg", "video/ogg"],
  ["nota.wav", "text/plain"],
]) {
  check(!isAudioFile(name, mime), `não é áudio: ${name} (${mime})`);
}

if (failed) process.exit(1);
console.log("audio-file ok");
