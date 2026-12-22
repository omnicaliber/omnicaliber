import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { hash, parseManifest, verifyArtifact } from './remote.mjs';

async function collect(output, inventory, format, deadline) {
  function checkDeadline() {
    if (Date.now() >= deadline) {
      throw new Error('Discovery deadline reached');
    }
  }
  const batch = {
    version: 1,
    format,
    scope: inventory.scope,
    startedAt: new Date().toISOString(),
    errors: [],
    items: [],
  };
  const seen = new Map();
  await mkdir(output, { mode: 0o700 });
  try {
    for await (const item of inventory.discover(deadline)) {
      checkDeadline();
      if (item.error) {
        batch.errors.push(item.error);
        continue;
      }
      const { id, url, revision } = item;
      const index = seen.get(id) ?? batch.items.length;
      if (!seen.has(id)) {
        seen.set(id, index);
        batch.items.push({ id, url, revision });
      }
      const entry = batch.items[index];
      if (item.listing) {
        entry.listings ??= [];
        entry.listings.push(item.listing);
      }
      if (entry.revision !== revision || entry.url !== url) {
        batch.errors.push(`Conflicting revisions of ${url}`);
        continue;
      }
      if (!item.capture || entry.sha256 || entry.error) {
        continue;
      }
      try {
        const folder = path.join(output, String(index + 1));
        await item.capture(folder);
        await recordCapture(entry, folder);
      } catch {
        entry.error = 'Could not save capture';
      }
      checkDeadline();
    }
    checkDeadline();
  } catch (error) {
    batch.errors.push(error.message);
  }
  batch.finishedAt = new Date().toISOString();
  batch.discoveryComplete = batch.errors.length === 0;
  batch.count = batch.items.length;
  return batch;
}

async function recordCapture(entry, folder) {
  const bytes = await readFile(path.join(folder, 'manifest.json'));
  const manifest = parseManifest(bytes);
  entry.sha256 = hash(bytes);
  entry.finalUrl = manifest.finalUrl;
  entry.captureComplete = manifest.complete;
}

async function verifiedCapture(output, directory, entry, identity) {
  const { bytes } = await verifyArtifact(output, {
    path: `${directory}/manifest.json`,
    sha256: entry.sha256,
  });
  const manifest = parseManifest(bytes);
  if (
    !entry.id ||
    identity(manifest) !== entry.id ||
    manifest.requestedUrl !== entry.url
  ) {
    throw new Error('Capture identity mismatch');
  }
  return manifest;
}

export function redactUrls(message) {
  return message.replaceAll(/(https?:\/\/[^\s?#]+)[?#]\S*/gi, '$1');
}

export async function runBatch(
  output,
  inventory,
  evaluate,
  {
    format = 'resource',
    identity = (manifest) => manifest.id,
    unit = 'resources',
    timeout = 300_000,
  } = {},
) {
  const deadline = Date.now() + timeout;
  const file = path.join(output, 'batch.json');
  const batch = inventory
    ? await collect(
        output,
        inventory,
        format,
        Math.min(deadline, Date.now() + 90_000),
      )
    : JSON.parse(await readFile(file, 'utf8'));
  if (
    batch?.format !== format ||
    batch?.version !== 1 ||
    !Array.isArray(batch.items) ||
    !Array.isArray(batch.errors)
  ) {
    throw new Error('Invalid batch manifest');
  }
  const isComplete =
    batch.discoveryComplete === true &&
    batch.errors.length === 0 &&
    batch.count === batch.items.length;
  for (const error of batch.errors) {
    process.stderr.write(`${redactUrls(String(error))}\n`);
  }
  let status = isComplete ? 0 : 2;
  let checked = 0;
  let captured = 0;
  for (const [index, entry] of batch.items.entries()) {
    const directory = String(index + 1);
    let result = 2;
    try {
      if (Date.now() >= deadline) {
        throw new Error('Batch deadline reached');
      }
      if (entry.error) {
        throw new Error(entry.error);
      }
      const folder = path.join(output, directory);
      let liveStatus;
      if (inventory && !entry.sha256) {
        liveStatus = await inventory.retrieve(entry, folder, deadline);
        await recordCapture(entry, folder);
      }
      const manifest = await verifiedCapture(
        output,
        directory,
        entry,
        identity,
      );
      if (manifest.complete) {
        captured++;
      }
      const outcome =
        liveStatus ?? (await evaluate(manifest, folder, deadline));
      if (manifest.complete && [0, 1].includes(outcome)) {
        result = outcome;
      }
    } catch (error) {
      if (inventory && entry) {
        entry.evaluationError = error.message;
      }
      process.stderr.write(
        `Item ${directory} (${redactUrls(String(entry?.url))}): ${redactUrls(error.message)}\n`,
      );
    }
    if (inventory && entry) {
      entry.status = result;
    }
    if (result !== 2) {
      checked++;
    }
    status = Math.max(status, result);
  }
  if (inventory) {
    await writeFile(file, JSON.stringify(batch, null, 2), { flag: 'wx' });
  }
  process.stdout.write(`captured ${captured}/${batch.items.length} ${unit}\n`);
  process.stdout.write(
    `${file}: discovery ${isComplete ? 'complete' : 'incomplete'}, checked ${checked}/${batch.items.length} discovered resources\n`,
  );
  return status;
}
