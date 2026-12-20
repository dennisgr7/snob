export type Tone = 'plain' | 'dim' | 'ok' | 'warn' | 'error' | 'info' | 'prompt';

export type Segment = string | { text: string; tone: Tone };

export type TerminalLine =
  | { command: string }
  | { output: string | Segment[]; art?: boolean };

export function plainLine(line: TerminalLine): string {
  if ('command' in line) return `$ ${line.command}`;
  const segments = typeof line.output === 'string' ? [line.output] : line.output;
  return segments.map((segment) => (typeof segment === 'string' ? segment : segment.text)).join('');
}
