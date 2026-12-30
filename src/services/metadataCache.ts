// Bound both entry count and retained text. The budget counts UTF-16
// code units in the serialized public data, not JS engine overhead.
export class MetadataCache<T> {
  private entries = new Map<string, { value: T; size: number; expires: number }>();
  private used = 0;

  constructor(private limit: number, private budget: number, private ttl: number) {}

  get(key: string) {
    const item = this.entries.get(key);
    if (!item) return;
    if (item.expires <= Date.now()) {
      this.drop(key);
      return;
    }
    this.entries.delete(key);
    this.entries.set(key, item);
    return item.value;
  }

  put(key: string, value: T, length: number) {
    this.drop(key);
    const size = key.length + length;
    if (this.limit <= 0 || size > this.budget) return;
    const now = Date.now();
    for (const [k, item] of this.entries) if (item.expires <= now) this.drop(k);
    while (this.entries.size >= this.limit || this.used + size > this.budget) {
      this.drop(this.entries.keys().next().value!);
    }
    this.entries.set(key, { value, size, expires: now + this.ttl });
    this.used += size;
  }

  private drop(key: string) {
    const item = this.entries.get(key);
    if (item) {
      this.used -= item.size;
      this.entries.delete(key);
    }
  }
}
