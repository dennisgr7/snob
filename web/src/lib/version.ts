import { readFileSync } from 'node:fs';
import { join } from 'node:path';

function workspaceVersion(): string {
  const manifest = readFileSync(join(process.cwd(), '..', 'Cargo.toml'), 'utf8');
  const table = manifest.split(/^\[workspace\.package\]\s*$/m)[1]?.split(/^\[/m)[0] ?? '';
  const version = /^version\s*=\s*"([^"]+)"/m.exec(table)?.[1];
  if (!version) throw new Error('No version in [workspace.package] of Cargo.toml');
  return version;
}

export const VERSION = workspaceVersion();
