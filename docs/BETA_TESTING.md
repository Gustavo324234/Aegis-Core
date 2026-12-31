# Guía de Beta Privada — Aegis OS

Gracias por ayudarnos a probar Aegis OS antes del lanzamiento público. Esta beta es reducida (máximo 5 personas) para detectar problemas reales de uso, instalación y ruteo de modelos.

## 1. Acceso

- **URL de la beta:** https://aegistest.orioncrea.com
- **Usuario y contraseña:** te los paso por mensaje privado (cada cuenta tiene su propia base de datos aislada y cifrada con SQLCipher).

## 2. Qué probar

Seguí este recorrido y avisame dónde se traba o resulta confuso:

1. **Inicio de sesión:** entrar con tu usuario y verificar que carga la interfaz.
2. **Conectar una clave gratuita:** ir a **Settings → Engine** y agregar una clave free (por ejemplo Gemini, Groq, Cerebras u OpenRouter). Si tenés más de una, agregá dos para probar la rotación.
3. **Chat básico y Router Inspector:** enviar varios mensajes seguidos y abrir el **Router v3 Inspector** en **Settings → Engine** para ver qué proveedor respondió.
4. **Memoria:** contarle un dato simple (por ejemplo un gasto o una preferencia) y preguntarlo en otro mensaje.
5. **Tarea en segundo plano:** pedir una tarea que lleve varios pasos y comprobar que el chat no se bloquea y recibís aviso al terminar.
6. **Un canal (opcional):** probar Telegram o Google Calendar si te resulta útil.

## 3. Cómo reportar problemas

1. Usá el botón **Report Bug** dentro de la interfaz: genera un paquete de diagnóstico con secretos redactados automáticamente.
2. Mandame por privado:
   - qué estabas intentando hacer,
   - qué pasó en su lugar (captura si podés),
   - la hora aproximada del problema (para ubicarlo rápido en los logs del servidor).
3. No incluyas API keys ni contraseñas en capturas o mensajes.

## 4. Qué esperar (y qué no)

- **Estable:** Router v3, chat web, memoria, aislamiento multiusuario.
- **Beta:** Telegram, WhatsApp, MCP, navegador integrado, Google Calendar, pipeline de ingeniería.
- **Experimental (no esperamos perfección todavía):** voz Siren / biometría, app móvil, plugins Wasm, Video Studio, Aegis Connect.

¡Gracias por tu tiempo y por el feedback honesto!
