import { execFileSync } from 'node:child_process';
import { copyFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
// Cargo metadata respects CARGO_TARGET_DIR and .cargo/config.toml overrides.
const metadata = JSON.parse(
  execFileSync(
    'cargo',
    ['metadata', '--locked', '--format-version=1', '--no-deps'],
    { cwd: root },
  ),
);
execFileSync('cargo', ['build', '--locked', '-p', 'omnicaliber-javascript'], {
  cwd: root,
  stdio: 'inherit',
});
let library = 'libomnicaliber_javascript.so';
if (process.platform === 'win32') {
  library = 'omnicaliber_javascript.dll';
} else if (process.platform === 'darwin') {
  library = 'libomnicaliber_javascript.dylib';
}
copyFileSync(
  `${metadata.target_directory}/debug/${library}`,
  new URL('../native.node', import.meta.url),
);
