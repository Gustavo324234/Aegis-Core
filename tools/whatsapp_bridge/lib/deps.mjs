let depsPromise = null;
export function loadWhatsAppDeps() {
  if (!depsPromise) {
    depsPromise = (async () => {
      const [{ Boom }, baileysMod, pinoMod, qrMod] = await Promise.all([
        import('@hapi/boom'),
        import('@whiskeysockets/baileys'),
        import('pino'),
        import('qrcode'),
      ]);
      const makeWASocket = baileysMod.default ?? baileysMod.makeWASocket;
      const pino = pinoMod.default ?? pinoMod;
      const QRCode = qrMod.default ?? qrMod;
      const logger = pino({ level: process.env.WA_LOG_LEVEL || 'silent' });
      return {
        Boom,
        makeWASocket,
        DisconnectReason: baileysMod.DisconnectReason,
        fetchLatestBaileysVersion: baileysMod.fetchLatestBaileysVersion,
        useMultiFileAuthState: baileysMod.useMultiFileAuthState,
        QRCode,
        logger,
      };
    })().catch((err) => {
      depsPromise = null;
      throw err;
    });
  }
  return depsPromise;
}
