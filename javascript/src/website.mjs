import { createHash } from 'node:crypto';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { chromium } from 'playwright';
import { BrowserProviders } from './browser-providers.mjs';
import { captureImageAlts } from './image-alt.mjs';

const imageExtensions = new Map([
  ['image/png', 'png'],
  ['image/jpeg', 'jpg'],
  ['image/svg+xml', 'svg'],
  ['image/webp', 'webp'],
  ['image/gif', 'gif'],
  ['image/avif', 'avif'],
]);

function httpUrl(value) {
  const url = new URL(value);
  if (
    !['http:', 'https:'].includes(url.protocol) ||
    url.username ||
    url.password
  ) {
    throw new Error('Use an HTTP(S) URL without embedded credentials');
  }
  return url.href;
}

function positiveInteger(value, name, maximum) {
  if (!Number.isSafeInteger(value) || value < 1 || value > maximum) {
    throw new Error(`${name} must be an integer between 1 and ${maximum}`);
  }
}

/**
Capture a single page. Artifact paths in the returned manifest are relative to output.
*/
export async function captureWebsite({
  url,
  output,
  mode = 'rendered',
  channel = 'chromium',
  width = 1280,
  height = 720,
  timeout = 30_000,
  readySelector,
  providers = [],
  analyses = [],
}) {
  url = httpUrl(url);
  if (!['static', 'rendered'].includes(mode)) {
    throw new Error('mode must be static or rendered');
  }
  if (!['chromium', 'chrome'].includes(channel)) {
    throw new Error('channel must be chromium or chrome');
  }
  if (mode === 'static' && readySelector) {
    throw new Error('ready-selector requires rendered mode');
  }
  if (
    mode === 'static' &&
    (providers.length > 0 || analyses.includes('image-alt'))
  ) {
    throw new Error('live-page analyses require rendered mode');
  }
  positiveInteger(width, 'width', 4096);
  positiveInteger(height, 'height', 4096);
  positiveInteger(timeout, 'timeout', 300_000);
  const providerHost = await BrowserProviders.load(providers, timeout);
  // Exclusive creation keeps stale artifacts from looking like a successful capture.
  await mkdir(output);
  const manifest = {
    version: 1,
    requestedUrl: url,
    mode,
    startedAt: new Date().toISOString(),
    viewport: { width, height, deviceScaleFactor: 1 },
    readiness: { event: 'load', selector: readySelector ?? null, timeout },
    scope:
      'one page; main-frame light DOM; requested images; viewport screenshot',
    complete: false,
    artifacts: [],
    images: [],
    errors: [],
    providers: [],
  };
  let browser;
  let timer;
  let isTimedOut = false;
  const pendingImages = [];
  let isCollecting = true;
  let retainedImageBytes = 0;
  async function save(file, bytes, kind) {
    await mkdir(path.dirname(path.join(output, file)), { recursive: true });
    await writeFile(path.join(output, file), bytes, { flag: 'wx' });
    const artifact = {
      path: file,
      kind,
      bytes: Buffer.byteLength(bytes),
      sha256: createHash('sha256').update(bytes).digest('hex'),
    };
    manifest.artifacts.push(artifact);
    return artifact;
  }
  async function saveImage(response, urls) {
    const record = { url: response.url(), urls, status: response.status() };
    manifest.images.push(record);
    try {
      if (!response.ok()) {
        throw new Error(`HTTP ${response.status()}`);
      }
      const contentType = (response.headers()['content-type'] ?? '')
        .split(';', 1)[0]
        .trim()
        .toLowerCase();
      record.contentType = contentType;
      const extension = imageExtensions.get(contentType);
      if (!extension) {
        throw new Error(`Unsupported image content type: ${contentType}`);
      }
      const bytes = await response.body();
      if (
        bytes.length > 10 * 1024 * 1024 ||
        retainedImageBytes + bytes.length > 100 * 1024 * 1024
      ) {
        throw new Error(
          'Image retention limit exceeded (10 MiB each, 100 MiB total)',
        );
      }
      retainedImageBytes += bytes.length;
      const id = createHash('sha256').update(record.url).digest('hex');
      record.path = `images/${id}.${extension}`;
      await save(record.path, bytes, 'referenced-image');
    } catch (error) {
      record.error = error.message;
      manifest.errors.push(`Image ${record.url}: ${error.message}`);
    }
  }
  try {
    await mkdir(path.join(output, 'images'));
    browser = await chromium.launch({ headless: true, channel, timeout });
    timer = setTimeout(() => {
      isTimedOut = true;
      void browser.close().catch(() => {});
    }, timeout);
    manifest.browser = { channel, version: browser.version() };
    const context = await browser.newContext({
      viewport: { width, height },
      deviceScaleFactor: 1,
      javaScriptEnabled: mode === 'rendered',
      serviceWorkers: 'block',
      acceptDownloads: false,
    });
    const page = await context.newPage();
    page.setDefaultTimeout(timeout);
    const seenImages = new Set();
    page.on('response', (response) => {
      if (
        !isCollecting ||
        (response.status() >= 300 && response.status() < 400)
      ) {
        return;
      }
      if (response.status() >= 400) {
        manifest.errors.push(`HTTP ${response.status()}: ${response.url()}`);
      }
      if (response.request().resourceType() !== 'image') {
        return;
      }
      const urls = [];
      for (
        let request = response.request();
        request;
        request = request.redirectedFrom()
      ) {
        urls.push(request.url());
      }
      const previous = manifest.images.find(
        (image) => image.url === response.url(),
      );
      if (previous) {
        previous.urls = [...new Set([...previous.urls, ...urls])];
        return;
      }
      if (seenImages.has(response.url())) {
        return;
      }
      seenImages.add(response.url());
      if (seenImages.size > 100) {
        manifest.errors.push(`Image count limit exceeded: ${response.url()}`);
        return;
      }
      pendingImages.push(saveImage(response, urls));
    });
    page.on('requestfailed', (request) => {
      if (isCollecting) {
        manifest.errors.push(
          `Request failed: ${request.url()}: ${request.failure()?.errorText}`,
        );
      }
    });
    page.on('pageerror', (error) => {
      if (isCollecting) {
        manifest.errors.push(`JavaScript: ${error.message}`);
      }
    });
    const response = await page.goto(url, { waitUntil: 'load', timeout });
    if (!response) {
      throw new Error('Navigation did not return an HTTP response');
    }
    manifest.finalUrl = response.url();
    manifest.status = response.status();
    const type = response.headers()['content-type'] ?? '';
    if (!/^text\/html(?:;|$)/i.test(type)) {
      throw new Error(`Expected text/html, received ${type}`);
    }
    const source = await response.body();
    // Rust HTML input is UTF-8. Preserve response bytes and reject unsupported encodings.
    new TextDecoder('utf-8', { fatal: true }).decode(source);
    const charset = /charset\s*=\s*["']?([^;\s"']+)/i.exec(type)?.[1];
    if (
      charset &&
      !['utf8', 'usascii'].includes(charset.toLowerCase().replaceAll('-', ''))
    ) {
      throw new Error(`Unsupported HTML charset: ${charset}`);
    }
    await save('source.html', source, 'response-html');
    if (readySelector) {
      await page.locator(readySelector).first().waitFor({ state: 'visible' });
    }
    await page.evaluate(async () => {
      await globalThis.document.fonts.ready;
      await Promise.all(
        Array.from(globalThis.document.images, async (image) => {
          // Offscreen lazy images may never start loading without scrolling.
          if (image.loading === 'lazy' && !image.complete) {
            return;
          }
          try {
            await image.decode();
          } catch {
            /*
            Failed images are recorded below.
            */
          }
        }),
      );
    });
    manifest.captureStartedAt = new Date().toISOString();
    if (mode === 'rendered') {
      await providerHost.prepare(page);
      const renderedHtml = await page.content();
      await save('rendered.html', renderedHtml, 'rendered-html');
      const elements = await page.evaluate(() => ({
        scope: 'main-frame light DOM',
        url: globalThis.location.href,
        scroll: { x: globalThis.scrollX, y: globalThis.scrollY },
        elements: Array.from(
          globalThis.document.querySelectorAll('*'),
          (element, index) => {
            const rect = element.getBoundingClientRect();
            const style = globalThis.getComputedStyle(element);
            return {
              index,
              tag: element.localName,
              attributes: Object.fromEntries(
                Array.from(element.attributes, (attribute) => [
                  attribute.name,
                  attribute.value,
                ]),
              ),
              rect: {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
              },
              style: {
                display: style.display,
                visibility: style.visibility,
                opacity: style.opacity,
              },
            };
          },
        ),
      }));
      await save(
        'elements.json',
        `${JSON.stringify(elements, null, 2)}\n`,
        'elements',
      );
      await save(
        'page.png',
        await page.screenshot({ type: 'png', timeout }),
        'screenshot',
      );
      if (analyses.includes('image-alt')) {
        manifest.imageAlt = await captureImageAlts(page, save);
      }
      await providerHost.analyze({ page, renderedHtml, elements, save });
    }
    manifest.documentUrl = page.url();
    manifest.imageReferences = await page.evaluate(() =>
      Array.from(globalThis.document.images, (image) => ({
        src: image.getAttribute('src'),
        srcset: image.getAttribute('srcset'),
        url: image.currentSrc || image.src,
        loaded: image.complete && image.naturalWidth > 0,
      })),
    );
    isCollecting = false;
    await Promise.all(pendingImages);
    for (const reference of manifest.imageReferences) {
      // Fragments select image content but are not sent in HTTP requests.
      const requestUrl = reference.url.split('#', 1)[0];
      const captured = manifest.images.some(
        (image) =>
          !image.error && image.path && image.urls.includes(requestUrl),
      );
      if (!captured || !reference.loaded) {
        manifest.errors.push(`Image reference not captured: ${reference.url}`);
      }
    }
    manifest.complete = manifest.errors.length === 0;
  } catch (error) {
    manifest.errors.push(error.message);
  } finally {
    isCollecting = false;
    clearTimeout(timer);
    try {
      await browser?.close();
    } catch (error) {
      manifest.errors.push(`Browser shutdown: ${error.message}`);
      manifest.complete = false;
    }
    await Promise.all(pendingImages);
    if (isTimedOut) {
      manifest.errors.push(`Capture exceeded ${timeout} ms`);
      manifest.complete = false;
    }
    manifest.finishedAt = new Date().toISOString();
    manifest.providers = await providerHost.finish(manifest, save);
    manifest.artifacts.sort((a, b) => a.path.localeCompare(b.path));
    manifest.images.sort((a, b) => a.url.localeCompare(b.url));
    await writeFile(
      path.join(output, 'manifest.json'),
      `${JSON.stringify(manifest, null, 2)}\n`,
      { flag: 'wx' },
    );
  }
  return manifest;
}
