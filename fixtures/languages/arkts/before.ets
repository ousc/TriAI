// 同一份知识快照
export function lookup(id: number): number {
  return id;
}

export function resolve(id: number): number {
  return lookup(id);
}
