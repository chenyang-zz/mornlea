export class BridgeProtocolError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "BridgeProtocolError";
  }
}

export type RecordLike = Record<string, unknown>;

/** A section becomes read-only once all present fields have passed validation. */
export type Writable<T> = { -readonly [K in keyof T]: T[K] };

export function asRecord(value: unknown, context: string): RecordLike {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new BridgeProtocolError(`桥协议 ${context} 必须是对象`);
  }
  return value as RecordLike;
}

/** Enforce the schema’s additionalProperties restriction on every object. */
export function requireKeys(record: RecordLike, allowed: readonly string[], context: string, optional: readonly string[] = []): void {
  const permitted = [...allowed, ...optional];
  for (const key of Object.keys(record)) {
    if (!permitted.includes(key)) {
      throw new BridgeProtocolError(`桥协议 ${context} 含未知属性「${key}」`);
    }
  }
}

/** String limits apply to both object fields and individual chat lines. */
export function requireBoundedString(value: unknown, max: number, context: string): string {
  if (typeof value !== "string") {
    throw new BridgeProtocolError(`桥协议 ${context} 必须是字符串`);
  }
  // Count Unicode code points like JSON Schema. The host checks encoded byte lengths.
  if (value.length > max) {
    throw new BridgeProtocolError(`桥协议 ${context} 超过 ${max} 码点上界`);
  }
  return value;
}

export function requireString(record: RecordLike, key: string, max: number, context: string): string {
  return requireBoundedString(record[key], max, `${context}.${key}`);
}

export function requireBoolean(record: RecordLike, key: string, context: string): boolean {
  const value = record[key];
  if (typeof value !== "boolean") {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 必须是布尔`);
  }
  return value;
}

export function requireEnum<T extends string>(
  record: RecordLike,
  key: string,
  allowed: readonly T[],
  context: string,
): T {
  const value = record[key];
  if (typeof value !== "string" || !(allowed as readonly string[]).includes(value)) {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 取值未知：「${String(value)}」`);
  }
  return value as T;
}

export function requireArray(record: RecordLike, key: string, context: string): readonly unknown[] {
  const value = record[key];
  if (!Array.isArray(value)) {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 必须是数组`);
  }
  return value;
}

export function requireVolume(record: RecordLike, key: string, context: string): number {
  const value = record[key];
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 必须是 [0,1] 内的有限数值`);
  }
  return value;
}

/** Reject fractional values even when they are within the configured range. */
export function requireInteger(
  record: RecordLike,
  key: string,
  min: number,
  max: number,
  context: string,
): number {
  const value = record[key];
  if (typeof value !== "number" || !Number.isInteger(value)) {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 必须是整数`);
  }
  if (value < min || value > max) {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 超出 ${min}..${max} 区间`);
  }
  return value;
}

/** Progress and durability share a finite unit interval. */
export function requireRatio(record: RecordLike, key: string, context: string): number {
  const value = record[key];
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) {
    throw new BridgeProtocolError(`桥协议 ${context}.${key} 必须是 [0,1] 内的有限比例`);
  }
  return value;
}

export function requireSingleLine(value: string, context: string): string {
  if (/[\r\n]/.test(value)) {
    throw new BridgeProtocolError(`桥协议 ${context} 不允许换行`);
  }
  return value;
}
