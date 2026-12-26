/** Decode locally. No network request, embedded link or address from a QR
 * code can change which server receives the one-time pairing code. */
export async function scanPairingImage(file: File) {
  if (file.size > 16 * 1024 * 1024 || !/^image\/(png|jpeg|webp)$/.test(file.type)) throw new Error();
  const bitmap = await createImageBitmap(file);
  try {
    const scale = Math.min(1, 1800 / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(bitmap.width * scale);
    canvas.height = Math.round(bitmap.height * scale);
    const context = canvas.getContext("2d");
    if (!context) throw new Error();
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    const pixels = context.getImageData(0, 0, canvas.width, canvas.height);
    const { default: decode } = await import("jsqr");
    const result = decode(pixels.data, pixels.width, pixels.height);
    if (!result || !/^[A-Za-z0-9_-]{20}$/.test(result.data)) throw new Error();
    return result.data;
  } finally { bitmap.close(); }
}
