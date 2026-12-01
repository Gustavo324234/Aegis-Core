# ADR-CAA-016 — Estrategia de embeddings para la memoria semántica

**Estado:** PROPOSED (pendiente de decisión de Tavo)
**Fecha:** 2026-11-30
**Arquitecto:** Arquitecto IA
**Epic:** Candidata a EPIC 66 — Memoria Temporal (no bloquea EPIC 64/65)
**Origen:** evaluación de la propuesta "Arquitectura de Memoria Sináptica Temporal" (`arquitectura_memoria_sinaptica_aegis_core.txt`)

---

## Contexto

Toda mejora de memoria (detección de contradicciones, búsqueda híbrida, consolidación) depende de que
los embeddings sean **semánticos** y **estables**. Hoy no se cumple ni lo uno ni lo otro. Verificado en el código:

1. **El embedding "local" no es semántico.** `LocalEmbeddingDriver`
   (`ank-core/src/chal/drivers/embeddings.rs`) usa hashing FNV de tokens y 3-gramas con proyección
   pseudo-aleatoria a 384 dimensiones. Detecta solapamiento léxico y morfológico, no sinonimia ni paráfrasis.
   Un umbral como "similitud > 0.82 = mismo hecho" solo captura casi-duplicados.
2. **Los embeddings semánticos reales solo vienen de la nube.** En `CognitiveHAL::new`
   (`chal/mod.rs`), si existe `CloudProxyDriver::from_env` se usa `CloudEmbeddingDriver`
   (`text-embedding-3-small` por defecto); si no, el hash local. No hay punto intermedio.
3. **El espacio vectorial no es estable.** El driver cloud y el local producen dimensiones distintas.
   `LanceSwapManager` fija la dimensión con el primer fragmento de cada tenant. Si el proveedor cambia después,
   `store_fragment` falla con "dimension mismatch" y `search` devuelve vacío con un `warn` y sin error.
   Los fragmentos ya guardados dejan de ser recuperables sin que nadie lo note.
4. **Privacidad.** Con el driver cloud activo, el texto de las conversaciones sale del dispositivo para
   embeberse, y se activa solo por haber una API key en el entorno, sin opt-in explícito por tenant.
   Esto está en tensión con la ley Privacy First del Codex.
5. **Restricción del Codex (Kernel Integrity):** no se pueden sumar dependencias pesadas de runtime al
   binario único. Esto descarta `fastembed` (arrastra ONNX Runtime y descarga de modelos), tal como se propuso.

## Opciones evaluadas

| # | Opción | A favor | En contra |
|---|---|---|---|
| A | Status quo (hash local o nube) | Cero trabajo | Los problemas 1, 3 y 4 siguen |
| B | `fastembed` (ONNX Runtime) | Calidad conocida, API simple | Viola Kernel Integrity; build y distribución más frágiles (ver CORE-341) |
| C | `llama-cpp-2` con modelo GGUF de embeddings | Ya es feature opcional (`local_llm`) | Compilación C++ en CI Windows; feature apagada por defecto |
| D | `candle` (Rust puro) con un modelo BERT pequeño | Sin runtime nativo externo | Tiempo de compilación; hay que medir peso y latencia |
| E | Endpoint de embeddings OpenAI-compatible local (p. ej. Ollama) | Casi sin peso en el binario; el driver es una variante del cloud | Requiere que el usuario tenga ese servicio |

## Decisión propuesta

**1. Cadena de drivers con identidad explícita** (opciones E y A, sin B):
   1. Endpoint local OpenAI-compatible, si responde (E).
   2. Nube, **solo con opt-in explícito del tenant** (hoy es implícito).
   3. Hash léxico, renombrado y documentado como `lexical-hash-v1`: es un respaldo léxico, no semántico.

**2. Identidad y versionado del embedding (se hace con cualquier opción):**
   - Cada fragmento y cada índice guardan `embedding_model_id` y `dimension`.
   - Un índice por `(tenant, embedding_model_id)`. Cambiar de modelo no rompe el anterior: dispara un re-embedding
     en segundo plano, y mientras tanto la búsqueda consulta ambos espacios.
   - Si una búsqueda no puede ejecutarse por mismatch, devuelve error observable, no vacío silencioso.

**3. Spike acotado para un embebido opcional (C o D)**, con criterios de aceptación medibles:
   - Aumento del binario menor a un límite que Tavo fija antes de empezar (propongo 30 MB).
   - Compila en el pipeline Windows y Linux sin pasos manuales nuevos.
   - Latencia por embedding en CPU modesta menor a 50 ms por texto corto.
   - Calidad ≥ umbral sobre un set de evaluación propio (ver abajo).
   - Si no cumple, la cadena del punto 1 queda como solución final.

**4. Set de evaluación propio:** unas 50 parejas consulta→hecho en español rioplatense, con casos reales del
   sandbox ("mi hija", "los neones a Guada") y paráfrasis, más algunos en inglés. Métricas: recall@5 y MRR.
   Sirve para comparar los embeddings y también para medir después cualquier mejora de memoria.

## Consecuencias

**Positivas:** la memoria deja de degradarse en silencio; se cierra la fuga implícita de texto a la nube;
se puede medir calidad antes de construir sobre ella; el binario no engorda sin evidencia.

**Negativas:** sin modelo embebido, un usuario sin Ollama ni opt-in a la nube queda con búsqueda léxica.
Es una limitación honesta que debe decirse en la UI y en el README, no un fallo oculto.

**Riesgos:** el re-embedding en segundo plano debe respetar Zero-Panic y no competir con el chat por CPU.

## Hallazgo colateral (independiente de este ADR)

`derive_swap_key` en `vcm/swap.rs` usa un secreto por defecto escrito en el código si falta
`AEGIS_MASTER_KEY`. Con eso, el cifrado de L3 deja de proteger frente a quien conozca el repositorio, que es público.
Requiere ticket propio de seguridad, y conviene resolverlo antes de que la memoria aumente su valor.

## Tickets derivados (a crear solo si se acepta)

| Tema | Tipo | Notas |
|---|---|---|
| Identidad y versionado de embeddings (`embedding_model_id`, índice por modelo, error en mismatch) | fix | Corrige un fallo latente actual; no depende de EPIC 66 |
| Driver de embeddings OpenAI-compatible local + opt-in cloud por tenant | feat | Cierra el punto 4 del contexto |
| Set de evaluación de memoria (50 parejas) | chore | Prerrequisito de cualquier mejora posterior |
| Spike de embedding embebido (C/D) | chore | Con los criterios del punto 3 |
| Clave de L3 sin secreto por defecto | fix | Seguridad; prioridad alta |

## Relación con otros tickets

CORE-349 (cifrado de L3), CORE-378-p5 (RAG local embebido), CORE-420 (directorio de personas).
