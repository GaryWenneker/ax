// How an `ax_neural_status` answer reads for the Status section of Settings.

export interface NeuralCapability {
  name: string;
  status: string;
  active: boolean;
  detail: string;
}

export interface NeuralFacts {
  enabled: boolean;
  mode: string;
  model: string;
  ranking: boolean;
  prediction: boolean;
  learning: boolean;
  /** What is wrong with the neural configuration, or `null`. */
  problem: string | null;
  capabilities: NeuralCapability[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');

/** `neuralEmbeddingInference` as "Neural embedding inference". */
function title(key: string): string {
  const words = key.replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Reads the answer. `null` when it is not one. */
export function parseNeural(raw: unknown): NeuralFacts | null {
  if (!isRecord(raw) || !('enabled' in raw)) return null;
  const capabilities = isRecord(raw.capabilities)
    ? Object.entries(raw.capabilities)
      .filter((entry): entry is [string, Record<string, unknown>] => isRecord(entry[1]))
      .map(([key, value]) => ({ name: title(key), status: text(value.status).replace(/_/g, ' ') || 'unknown', active: value.status === 'active', detail: text(value.detail) }))
      .sort((a, b) => a.name.localeCompare(b.name))
    : [];
  return {
    enabled: raw.enabled === true,
    mode: text(raw.mode) || 'unknown',
    model: text(raw.model) || 'unknown',
    ranking: raw.rankingActive === true,
    prediction: raw.predictionActive === true,
    learning: raw.learningEnabled === true,
    problem: text(raw.configError) || null,
    capabilities,
  };
}
