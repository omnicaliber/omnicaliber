/* eslint-disable unicorn/prefer-dom-node-text-content -- Page context requires rendered text. */
/* biome-ignore-all lint/performance/useDomNodeTextContent: Context must use rendered text rather than hidden/script content. */
// Each pair owns its own capture interval; it is not a rendered.html byte span.
export async function captureImageAlts(page, save) {
  const result = {
    version: 1,
    scope:
      'visible main-frame light-DOM img elements; displayed pixels and nearby text; excludes frames, shadow DOM, CSS backgrounds, and offscreen lazy images',
    records: [],
    errors: [],
  };
  let images = [];
  try {
    images = await page.$$('img');
    if (images.length > 100) {
      result.errors.push(
        'Image-alt capture limited to the first 100 of ' +
          images.length +
          ' images',
      );
    }
    result.records = images.slice(0, 100).map((_, index) => ({
      index,
      status: 'inconclusive',
      reason: 'Capture did not reach this image',
    }));
    for (const [index, element] of images.slice(0, 100).entries()) {
      const record = result.records[index];
      let observer;
      try {
        // Observe the whole document: changes to surrounding context matter too.
        observer = await page.evaluateHandle(() => {
          const state = { changed: false };
          state.observer = new globalThis.MutationObserver(() => {
            state.changed = true;
          });
          state.observer.observe(globalThis.document, {
            subtree: true,
            childList: true,
            attributes: true,
            characterData: true,
          });
          return state;
        });

        const before = await element.evaluate((img) => {
          const rect = img.getBoundingClientRect();
          return {
            alt: img.getAttribute('alt'),
            url: img.currentSrc,
            loaded: img.complete && img.naturalWidth > 0,
            visible:
              img.checkVisibility({
                checkOpacity: true,
                checkVisibilityCSS: true,
              }) &&
              rect.width > 0 &&
              rect.height > 0,
            context: {
              pageTitle: globalThis.document.title,
              heading: globalThis.document.querySelector('h1')?.innerText ?? '',
              nearbyText:
                (img.closest('figure') ?? img.parentElement)?.innerText ?? '',
              link: img.closest('a')?.getAttribute('href') ?? null,
            },
            html: img.outerHTML,
            pixels: rect.width * rect.height,
          };
        });
        Object.assign(record, before);
        if (
          !before.visible ||
          before.alt === null ||
          before.alt.trim() === ''
        ) {
          record.status = 'omitted';
          record.reason = before.visible
            ? 'Missing or empty alt: use image-alt for presence; decorative purpose requires human review'
            : 'Not visible';
          continue;
        }
        if (before.pixels > 8_000_000) {
          throw new Error('Image element exceeds 8 million pixels');
        }
        if (!before.loaded) {
          throw new Error('Image has not decoded');
        }
        if (JSON.stringify(before).length > 16_000) {
          throw new Error('Image context exceeds 16000 characters');
        }
        const png = await element.screenshot({ type: 'png', timeout: 5000 });
        const after = await element.evaluate((img) => ({
          html: img.outerHTML,
          url: img.currentSrc,
          loaded: img.complete && img.naturalWidth > 0,
          context: {
            pageTitle: globalThis.document.title,
            heading: globalThis.document.querySelector('h1')?.innerText ?? '',
            nearbyText:
              (img.closest('figure') ?? img.parentElement)?.innerText ?? '',
            link: img.closest('a')?.getAttribute('href') ?? null,
          },
        }));
        const changed = await observer.evaluate(
          (state) => state.changed || state.observer.takeRecords().length > 0,
        );
        if (
          changed ||
          before.html !== after.html ||
          before.url !== after.url ||
          !after.loaded ||
          JSON.stringify(before.context) !== JSON.stringify(after.context)
        ) {
          throw new Error('Image or page context changed during capture');
        }
        record.image = `images/alt-${index}.png`;
        await save(record.image, png, 'image-alt-pixels');
        record.status = 'ready';
        delete record.reason;
      } catch (error) {
        record.reason = error.message;
      } finally {
        if (observer) {
          try {
            await observer.evaluate((state) => state.observer.disconnect());
          } catch {
            // A closed page has already been recorded as a capture failure.
          }
          await observer.dispose();
        }
      }
    }
    if (
      !(await page.evaluate((original) => {
        const current = [...globalThis.document.images];
        return (
          current.length === original.length &&
          current.every((element, index) => element === original[index])
        );
      }, images))
    ) {
      result.errors.push('Image inventory changed during capture');
    }
  } catch (error) {
    result.errors.push(`Image-alt capture incomplete: ${error.message}`);
  } finally {
    for (const element of images) {
      try {
        await element.dispose();
      } catch {
        /*
        The page may already be closed.
        */
      }
    }
  }
  await save(
    'image-alt-contexts.json',
    `${JSON.stringify(result, null, 2)}\n`,
    'image-alt-contexts',
  );
  return { records: result.records.length, scope: result.scope };
}
