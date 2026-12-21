import type { EnvironmentDto } from "./types";

export interface EnvironmentRowView {
  id: string;
  key: string;
  value: string;
  layer: string;
  enabled: boolean;
}

/**
 * Merges environment variables in layer precedence order (later layers win).
 * Missing layers are ignored. Keys are taken as stored by the backend.
 */
export function mergeEnvironmentVariables(
  environments: EnvironmentDto[],
  layers: readonly string[],
): Record<string, string> {
  const byName = new Map<string, EnvironmentDto>();
  for (const env of environments) {
    byName.set(env.name, env);
  }
  const merged: Record<string, string> = {};
  for (const layer of layers) {
    const env = byName.get(layer);
    if (!env) {
      continue;
    }
    for (const [key, value] of Object.entries(env.variables ?? {})) {
      merged[key] = value;
    }
  }
  return merged;
}

/**
 * Flattens backend environment files into editable UI rows.
 * Ids are deterministic (`env-<layer>-<index>`) so rows remain stable across reloads.
 */
export function flattenEnvironmentRows(environments: EnvironmentDto[]): EnvironmentRowView[] {
  const rows: EnvironmentRowView[] = [];
  for (const env of environments) {
    let index = 0;
    for (const [key, value] of Object.entries(env.variables ?? {})) {
      rows.push({
        id: `env-${env.name}-${index}`,
        key,
        value,
        layer: env.name,
        enabled: true,
      });
      index += 1;
    }
  }
  return rows;
}
