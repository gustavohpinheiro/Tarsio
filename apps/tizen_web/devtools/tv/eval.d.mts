export function parseEvalArgs(
  argv: string[],
  existsFn?: (p: string) => boolean,
  readFn?: (p: string) => string,
): { expression: string; timeoutMs: number };
