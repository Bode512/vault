# Backup Fotos — Arquitectura de Bóveda Cifrada (`BFV1`) y Galería Privada

Backup Fotos está construido directamente sobre la base oficial de [LocalSend](https://github.com/localsend/localsend) (licencia Apache 2.0). Se conserva intacta la arquitectura Flutter/Dart + Rust (`packages/core` y `packages/localsend_isolates`), el descubrimiento multicast, mTLS, códigos QR, transferencia de archivos, progreso, reintentos y manejo de errores.

## 1. Objetivos de seguridad

1. **Cero texto plano en disco durante la recepción**: los archivos enviados en modo bóveda se cifran en flujo (*streaming*) dentro de Rust conforme llegan por HTTP/HTTPS (`FileUploadTarget::Stream`). Nunca se escriben en la carpeta de recepción ni en archivos temporales descifrados.
2. **Criptografía reconocida y mantenida**: no se implementa criptografía propia. Se reutilizan crates auditados del ecosistema RustCrypto ya presentes en el `Cargo.lock` del proyecto:
   - `aes-gcm = "0.10.3"` (AES-256-GCM, AEAD estándar con aceleración por hardware AES-NI en x86_64 y ARMv8 Crypto Extensions en Android).
   - `hkdf = "0.12.4"` + `sha2 = "0.10.9"` (HKDF-SHA256 para derivación de subclave única por archivo).
   - `zeroize = "1.9.0"` (limpieza de claves sensibles en memoria al liberar).
   - `rand = "0.10.2"` (CSPRNG del sistema operativo).
3. **Protección de claves del sistema operativo**: la clave maestra de la bóveda (256 bits) se almacena mediante los mecanismos seguros nativos del SO a través de `flutter_secure_storage` (DPAPI en Windows, Android Keystore en Android). La clave solo reside descifrada en memoria durante la sesión activa.
4. **Autenticación de dispositivos**: se conserva el modelo mTLS con certificados por dispositivo y verificación de huella SHA-256 (*fingerprint*) propio de LocalSend.

## 2. Formato de archivo cifrado `BFV1` (acceso aleatorio)

Un cifrado AEAD de bloque único obliga a leer y descifrar el archivo completo antes de verificar o reproducir el primer byte, lo que impide la reproducción eficiente de vídeos MP4 grandes y la búsqueda temporal (*seeking*).

Por ello, `BFV1` utiliza **cifrado AEAD por fragmentos (*chunked AEAD*)** con sobrecarga fija por fragmento:

```
Cabecera (64 bytes, autenticada como AAD en cada fragmento):
  [0..4]   magic          = "BFV1"
  [4..6]   version        = u16 LE (1)
  [6..8]   algorithm      = u16 LE (1 = AES-256-GCM)
  [8..12]  chunk_size     = u32 LE (por defecto: 262 144 bytes = 256 KiB)
  [12..20] plaintext_size = u64 LE (tamaño exacto del archivo original)
  [20..44] file_salt      = 24 bytes aleatorios únicos por archivo
  [44..64] reserved       = 20 bytes en cero

Cuerpo:
  Para cada fragmento i = 0 .. num_chunks - 1:
    ciphertext (plain_len bytes) || gcm_tag (16 bytes)
```

### Propiedades criptográficas

- **Subclave única por archivo** (32 bytes):
  `file_key = HKDF-SHA256(ikm = master_key, salt = file_salt, info = "bfv1-file-key-aes256gcm")`
- **Nonce único por fragmento** (12 bytes / 96 bits):
  `nonce[0..4] = file_salt[0..4]`
  `nonce[4..12] = chunk_index (u64 LE)`
  Como `file_key` es única por archivo (derivada con 192 bits de `file_salt` aleatorio), ningún par `(file_key, nonce)` se reutiliza jamás.
- **AAD (datos adicionales autenticados)** por fragmento (73 bytes):
  `header[0..64] || chunk_index (u64 LE) || is_final (u8: 1 en el último fragmento, 0 en el resto)`
- **Protección contra ataques**:
  - Impide reordenación, duplicación o intercambio de fragmentos entre archivos.
  - Impide truncamiento silencioso (el bit `is_final` y `plaintext_size` están autenticados).
  - Impide manipulación de la cabecera.

### Cálculo O(1) para búsqueda aleatoria (vídeos MP4)

Para leer cualquier rango de bytes en claro `[start, end]`:

```
chunk_index = start / chunk_size
disk_offset = 64 + chunk_index * (chunk_size + 16)
```

Solo se leen y descifran los fragmentos que solapan con `[start, end]`, manteniendo el uso de memoria acotado (unos pocos centenares de KiB por petición) incluso para vídeos de varios GB.

## 3. Estructura de directorios de la bóveda

Dentro del directorio de datos privados de la aplicación (`<appSupportDir>/vault/`):

```
vault/
  items/<uuid>.bfv      # Archivo multimedia cifrado (BFV1)
  thumbs/<uuid>.bfv     # Miniatura cifrada (BFV1, JPEG/PNG generado en memoria)
  index.bfv             # Manifiesto JSON cifrado (metadatos: nombre, tipo, tamaño, fecha, origen, sha256)
```

Durante la recepción de un archivo se escribe primero en `<uuid>.bfv.part`. Solo se renombra atómicamente a `<uuid>.bfv` tras verificar el tamaño exacto y, si el emisor lo proporcionó, el checksum SHA-256. En caso de cancelación o error, el `.part` se elimina inmediatamente.

## 4. Galería multimedia privada y streaming de vídeo MP4

- **Fotografías**: se descifran en memoria (`Uint8List`) y se muestran con `Image.memory` dentro de un visor con `PageView`, `InteractiveViewer` (zoom táctil/rueda) y pantalla completa. No se exporta ninguna copia automáticamente.
- **Miniaturas**: se leen descifradas en memoria y se muestran en cuadrícula responsiva (móvil/escritorio).
- **Vídeos MP4 grandes**: servidor HTTP/1.1 local autenticado en Rust vinculado estrictamente a `127.0.0.1:0` (puerto efímero solo accesible desde la propia máquina):
  - Cada sesión genera un token aleatorio de 256 bits incluido en la ruta (`/stream/<token>/<uuid>`). Peticiones sin token válido devuelven `403`.
  - Soporta `Accept-Ranges: bytes` y `206 Partial Content` leyendo directamente fragmentos `BFV1` descifrados en memoria con buffers acotados.
  - Nunca escribe el vídeo descifrado en disco ni en caché temporal.
  - Compatible con `media_kit` / `video_player` en Windows y Android, permitiendo reproducción progresiva, pausa, volumen y búsqueda temporal (*seek*).

## 5. Licencias y atribución

- LocalSend: Apache License 2.0 (`LICENSE`). Se conservan todos los avisos de copyright y atribución originales.
- Backup Fotos añade el módulo de bóveda cifrada y galería privada manteniendo compatibilidad de licencia Apache 2.0.
- Crates Rust utilizados para la bóveda (ya presentes en `Cargo.lock`): `aes-gcm` (MIT/Apache-2.0), `hkdf` (MIT/Apache-2.0), `sha2` (MIT/Apache-2.0), `zeroize` (MIT/Apache-2.0), `hex` (MIT/Apache-2.0).
