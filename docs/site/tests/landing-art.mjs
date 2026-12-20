import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { decodePng } from '../../../tools/browser/png.mjs';

export function registerLandingArtTests({ visit, withPage }) {
  test('a missing studio texture leaves the grid without an empty keyboard stop and a restored page retries', () => withPage({
    reducedMotion: 'reduce',
  }, async page => {
    const texture = '**/studio-small-08.rgbe.png';
    await page.route(texture, route => route.fulfill({ status: 404 }), { times: 1 });
    const failed = page.waitForResponse(texture);
    await visit(page, '/');
    expect((await failed).status()).toBe(404);
    const art = page.locator('#landing-art');
    await page.locator('#landing-grid-trace').waitFor();
    expect(await art.locator('canvas').isVisible()).toBe(false);
    await art.focus();
    expect(await art.evaluate(element => element === document.activeElement)).toBe(false);
    await page.evaluate(() => {
      dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
      dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
    });
    await art.locator('canvas').waitFor();
    await art.focus();
    expect(await art.evaluate(element => element === document.activeElement)).toBe(true);
  }));

  test('the landing pearl traces its grid, scales and fades through a diagonal chrome swipe with a moving chromatic edge and supports deliberate input with reduced motion', () => withPage({ reducedMotion: 'no-preference', colorScheme: 'light' }, async page => {
    const errors = [], artRequests = [];
    const cdp = await page.context().newCDPSession(page);
    const setMedia = (gamut, motion) => cdp.send('Emulation.setEmulatedMedia', { features: [
      { name: 'color-gamut', value: gamut },
      { name: 'prefers-reduced-motion', value: motion },
      { name: 'prefers-color-scheme', value: 'light' },
    ] });
    await setMedia('srgb', 'no-preference');
    page.on('pageerror', error => errors.push(error.message));
    page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
    page.on('request', request => {
      const path = new URL(request.url()).pathname;
      if (/^\/assets\/landing-art\.[^.]+\.js$/.test(path)) artRequests.push(path);
    });
    await visit(page, '/docs');
    expect(artRequests).toEqual([]);
    await page.clock.install({ time: 0 });
    await page.clock.pauseAt(1000);
    await visit(page, '/');
    const stage = page.locator('#landing-icon-stage');
    const ready = async () => {
      const canvas = page.locator('#landing-art canvas');
      await canvas.waitFor({ state: 'visible' });
      await page.locator('#landing-grid-trace').waitFor({ state: 'visible' });
      await stage.scrollIntoViewIfNeeded();
      await stage.locator('img').evaluateAll(images => Promise.all(images.map(image => image.decode())));
    };
    await ready();
    expect(artRequests.length).toBeGreaterThan(0);
    const artOnly = '#landing-grid, #landing-grid-trace { visibility: hidden !important; }';
    const gridOnly = '#landing-art canvas { visibility: hidden !important; }';
    const backgroundOnly = '#landing-art canvas, #landing-grid, #landing-grid-trace { visibility: hidden !important; }';
    const isolatedScreenshot = async style => {
      const sheet = await page.addStyleTag({ content: style });
      const clip = await stage.evaluate(element => {
        const box = element.getBoundingClientRect();
        return { x: Math.round(box.x + scrollX), y: Math.round(box.y + scrollY), width: Math.ceil(box.width), height: Math.ceil(box.height) };
      });
      try { return await page.screenshot({ clip, animations: 'disabled' }); }
      finally { await sheet.evaluate(element => element.remove()); }
    };
    let background = await isolatedScreenshot(backgroundOnly);
    const pixels = async (style = artOnly) => {
      const png = await isolatedScreenshot(style);
      const { edgeSamples, edgeChroma, ...coverage } = await page.evaluate(async ({ imageBytes, backgroundBytes, contrastThreshold }) => {
        const image = new Image(), grid = new Image();
        image.src = `data:image/png;base64,${imageBytes}`;
        grid.src = `data:image/png;base64,${backgroundBytes}`;
        await Promise.all([image.decode(), grid.decode()]);
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
        context.clearRect(0, 0, canvas.width, canvas.height);
        context.drawImage(grid, 0, 0);
        const base = context.getImageData(0, 0, canvas.width, canvas.height).data;
        let painted = 0, vivid = 0;
        const tones = [], outerTones = [], edgeTones = [], edgeSamples = [];
        const diagonalContrast = [0, 0], diagonalCount = [0, 0];
        const innerRadius = Math.min(canvas.width, canvas.height) * 0.14;
        const luminance = offset => data[offset] * 0.2126 + data[offset + 1] * 0.7152 + data[offset + 2] * 0.0722;
        let minX = canvas.width, minY = canvas.height, maxX = 0, maxY = 0;
        for (let i = 0; i < data.length; i += 4) {
          const x = i / 4 % canvas.width;
          const y = Math.floor(i / 4 / canvas.width);
          const radius = Math.hypot(x - canvas.width / 2, y - canvas.height / 2) / Math.min(canvas.width, canvas.height);
          if (radius > 0.15 && radius < 0.175) outerTones.push(luminance(i));
          if (radius > 0.17 && radius < 0.185) {
            edgeTones.push(Math.max(data[i], data[i + 1], data[i + 2]) - Math.min(data[i], data[i + 1], data[i + 2]));
            edgeSamples.push(data[i] - data[i + 1], data[i + 2] - data[i + 1]);
          }
          if ((x - canvas.width / 2) ** 2 + (y - canvas.height / 2) ** 2 < innerRadius ** 2) {
            tones.push(luminance(i));
            if (Math.max(data[i], data[i + 1], data[i + 2]) - Math.min(data[i], data[i + 1], data[i + 2]) > 75) vivid++;
          }
          const contrast = Math.max(Math.abs(data[i] - base[i]), Math.abs(data[i + 1] - base[i + 1]), Math.abs(data[i + 2] - base[i + 2]));
          const diagonal = x < canvas.width / 2 ? 0 : 1, offset = diagonal === 0 ? -0.08 : 0.08;
          if (Math.abs(x / canvas.width - 0.5 - offset) < 0.012 && Math.abs(y / canvas.height - 0.5 - offset) < 0.012) {
            diagonalContrast[diagonal] += contrast;
            diagonalCount[diagonal]++;
          }
          if (contrast <= contrastThreshold) continue;
          minX = Math.min(minX, x); minY = Math.min(minY, y);
          maxX = Math.max(maxX, x); maxY = Math.max(maxY, y);
          painted++;
        }
        const gridMarks = [[261, 0], [60, 60], [164, 80], [430, 13], [381, 57], [330, 144]].map(([px, py]) => {
          const cx = Math.round(px / 522 * canvas.width), cy = Math.round(py / 524.411 * canvas.height);
          let contrast = 0;
          for (let y = Math.max(0, cy - 2); y <= Math.min(canvas.height - 1, cy + 2); y++) {
            for (let x = Math.max(0, cx - 2); x <= Math.min(canvas.width - 1, cx + 2); x++) {
              const offset = (y * canvas.width + x) * 4;
              contrast += Math.abs(data[offset] - base[offset]);
            }
          }
          return contrast > 10;
        });
        for (const sample of [tones, outerTones, edgeTones]) sample.sort((a, b) => a - b);
        return {
          painted, vivid, interior: tones.length,
          edgeSamples, edgeChroma: edgeTones[Math.floor(edgeTones.length * 0.95)],
          highlight: tones[Math.floor(tones.length * 0.95)], shadow: tones[Math.floor(tones.length * 0.1)],
          diagonalContrast: diagonalContrast.map((value, i) => value / diagonalCount[i]),
          outerHighlight: outerTones[Math.floor(outerTones.length * 0.95)],
          gridMarks, width: maxX - minX + 1, height: maxY - minY + 1,
          centerX: (minX + maxX) / 2, centerY: (minY + maxY) / 2,
        };
      }, { imageBytes: png.toString('base64'), backgroundBytes: background.toString('base64'), contrastThreshold: style === artOnly ? 3 : 12 });
      return {
        hash: createHash('sha256').update(png).digest('hex'), ...coverage,
        ...(style === artOnly ? { edgeChroma, edgeHash: createHash('sha256').update(new Int16Array(edgeSamples)).digest('hex') } : {}),
        ...(style === gridOnly || style === artOnly ? { rgba: decodePng(png).data } : {}),
      };
    };
    const control = page.locator('#landing-art');
    const label = 'Pearlescent sphere. Move your pointer or use arrow keys to tilt.';
    expect(await control.getAttribute('aria-label')).toBe(label);
    expect(await page.locator('#landing-style-cycle, #landing-style-name').count()).toBe(0);
    const initialGrid = await pixels(gridOnly);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(180);
    expect((await pixels(gridOnly)).gridMarks).toEqual([true, false, false, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(270);
    const earlyGrid = await pixels(gridOnly);
    expect(earlyGrid.painted).toBeGreaterThan(initialGrid.painted + 20);
    expect(earlyGrid.gridMarks).toEqual([true, true, true, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(350);
    const curvedGrid = await pixels(gridOnly);
    expect(curvedGrid.gridMarks).toEqual([true, true, true, true, true, true]);
    expect(curvedGrid.painted).toBeGreaterThan(earlyGrid.painted + 20);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(180);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(300);
    const appearing = await pixels();
    expect(appearing.painted).toBeGreaterThan(100);
    await page.clock.runFor(70);
    const fading = await pixels();
    expect(fading.width).toBeGreaterThan(appearing.width + 4);
    await page.clock.runFor(316);
    const complete = await pixels();
    const completeGrid = await pixels(gridOnly);
    expect(completeGrid.gridMarks).toEqual([true, true, true, true, true, true]);
    expect(completeGrid.painted).toBeGreaterThan(earlyGrid.painted * 1.1);
    expect(complete.width).toBeGreaterThan(appearing.width + 8);
    expect(complete.width).toBeGreaterThanOrEqual(fading.width);
    for (const contrast of complete.diagonalContrast) expect(contrast).toBeGreaterThan(10);
    const revealed = frame => frame.diagonalContrast.map((contrast, i) => contrast / complete.diagonalContrast[i]);
    const earlyReveal = revealed(appearing), midReveal = revealed(fading);
    expect(earlyReveal[0]).toBeGreaterThan(0.03);
    expect(earlyReveal[0]).toBeLessThan(0.5);
    expect(midReveal[0]).toBeGreaterThan(earlyReveal[0] + 0.1);
    expect(midReveal[0]).toBeLessThan(0.8);
    expect(midReveal[0]).toBeGreaterThan(midReveal[1] + 0.3);
    const stageBox = await stage.boundingBox();
    expect(Math.abs(stageBox.width - 391.5)).toBeLessThan(1);
    const expectSphere = frame => {
      expect(frame.painted).toBeGreaterThan(100);
      expect(Math.abs(frame.width - stageBox.width * 195.708 / 522)).toBeLessThanOrEqual(4);
      expect(Math.abs(frame.width - frame.height)).toBeLessThanOrEqual(3);
      expect(Math.abs(frame.centerX - stageBox.width * 261.554 / 522)).toBeLessThanOrEqual(3);
      expect(Math.abs(frame.centerY - stageBox.height * 262.759 / 524.411)).toBeLessThanOrEqual(3);
    };
    const expectPearl = frame => {
      expectSphere(frame);
      expect(Math.max(frame.highlight, frame.outerHighlight)).toBeGreaterThan(190);
      expect(frame.highlight - frame.shadow).toBeGreaterThan(35);
      expect(frame.vivid).toBeLessThan(frame.interior * 0.2);
    };
    expectPearl(complete);
    expect(complete.edgeChroma).toBeGreaterThan(8);
    await page.clock.runFor(600);
    const chromatic = await pixels();
    expectPearl(chromatic);
    expect(chromatic.hash).not.toBe(complete.hash);
    expect(chromatic.edgeHash).not.toBe(complete.edgeHash);
    const rotations = new Set([chromatic.hash]);
    for (const advance of [4000, 4000, 4000]) {
      await page.clock.runFor(advance);
      const rotated = await pixels();
      expectSphere(rotated);
      rotations.add(rotated.hash);
      expect(await control.getAttribute('aria-label')).toBe(label);
      expect(await page.locator('#landing-art canvas').evaluate(canvas => getComputedStyle(canvas).opacity)).toBe('1');
    }
    expect(rotations.size).toBe(4);
    await page.mouse.move(stageBox.x + stageBox.width / 2, stageBox.y + stageBox.height / 2);
    const stationary = await pixels();
    await page.clock.runFor(1200);
    const flowing = await pixels();
    expectSphere(flowing);
    expect(flowing.hash).not.toBe(stationary.hash);
    expect(flowing.edgeHash).not.toBe(stationary.edgeHash);

    await setMedia('srgb', 'reduce');
    await visit(page, '/');
    await ready();
    const still = await pixels();
    const stillGrid = await pixels(gridOnly);
    const expectSamePixels = (actual, expected) => {
      expect(actual.length).toBe(expected.length);
      // Repainting hairlines or equivalent tilt can round a channel by one level.
      let difference = 0;
      for (let i = 0; i < actual.length; i++) difference = Math.max(difference, Math.abs(actual[i] - expected[i]));
      expect(difference).toBeLessThanOrEqual(1);
    };
    const expectSameGrid = (actual, expected) => {
      const { hash: actualHash, rgba: actualRgba, ...actualCoverage } = actual;
      const { hash: expectedHash, rgba: expectedRgba, ...expectedCoverage } = expected;
      expect(actualCoverage).toEqual(expectedCoverage);
      expectSamePixels(actualRgba, expectedRgba);
    };
    expectSameGrid(stillGrid, completeGrid);
    expect(Math.abs(still.width - complete.width)).toBeLessThanOrEqual(2);
    expect(Math.abs(still.shadow - complete.shadow)).toBeLessThan(4);
    expect(Math.abs(still.highlight - complete.highlight)).toBeLessThan(4);
    expect(complete.edgeChroma).toBeGreaterThan(still.edgeChroma * 0.8);
    expectPearl(still);
    await page.clock.runFor(8000);
    expect(await control.getAttribute('aria-label')).toBe(label);
    expect(await pixels()).toEqual(still);
    expectSameGrid(await pixels(gridOnly), stillGrid);
    expect((await pixels(backgroundOnly)).hash).not.toBe(still.hash);

    await page.getByRole('switch', { name: 'Dark mode' }).click();
    await page.clock.runFor(32);
    background = await isolatedScreenshot(backgroundOnly);
    const dark = await pixels();
    expectPearl(dark);
    expect(dark.hash).not.toBe(still.hash);
    expect((await pixels(backgroundOnly)).hash).not.toBe(dark.hash);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(dark);

    const box = await control.boundingBox();
    await page.mouse.move(0, 0);
    const neutral = await pixels();
    await control.press('ArrowRight');
    await control.press('ArrowRight');
    await control.evaluate(element => element.blur());
    const keyboardTilt = await pixels();
    await control.press('Escape');
    await control.evaluate(element => element.blur());
    await page.mouse.move(box.x + box.width * (0.5 + 0.3 / 0.88), box.y + box.height / 2);
    const hovered = await pixels();
    expect(hovered.hash).not.toBe(neutral.hash);
    expectSamePixels(hovered.rgba, keyboardTilt.rgba);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(hovered);
    const nextPointer = () => control.evaluateHandle(element => ({
      event: new Promise(resolve => element.addEventListener('pointerdown', event => resolve({
        id: event.pointerId, prevented: event.defaultPrevented,
      }), { once: true })),
    }));
    const pointer = await nextPointer();
    await page.mouse.down();
    const mouseDown = await pointer.evaluate(value => value.event);
    await pointer.dispose();
    expect(mouseDown.prevented).toBe(false);
    expect(await control.evaluate((element, id) => element.hasPointerCapture(id), mouseDown.id)).toBe(false);
    expect(await control.evaluate(element => ({
      focusOutline: element.matches(':focus-visible'), cursor: getComputedStyle(element).cursor,
      touchAction: getComputedStyle(element).touchAction,
    }))).toEqual({ focusOutline: false, cursor: 'default', touchAction: 'auto' });
    expect(await pixels()).toEqual(hovered);
    await page.mouse.up();
    await page.mouse.move(0, 0);
    expect(await pixels()).toEqual(neutral);
    await control.press('ArrowRight');
    expect((await pixels()).hash).not.toBe(neutral.hash);
    await control.evaluate(element => element.blur());

    await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
    try {
      const beforeTouch = await pixels();
      const touchPointer = await nextPointer();
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + box.width / 2, y: box.y + box.height / 2, id: 0 }] });
      const touchDown = await touchPointer.evaluate(value => value.event);
      await touchPointer.dispose();
      expect(touchDown.prevented).toBe(false);
      // Keep this move below the browser's pan threshold; the full swipe is checked below.
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: box.x + box.width / 2 - 3, y: box.y + box.height / 2 - 2, id: 0 }] });
      expect(await pixels()).toEqual(beforeTouch);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(beforeTouch);
    } finally {
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    }

    await setMedia('srgb', 'no-preference');
    await visit(page, '/');
    await ready();
    background = await isolatedScreenshot(backgroundOnly);
    await page.clock.runFor(1350);
    const darkAppearing = await pixels();
    await page.clock.runFor(316);
    const darkComplete = await pixels();
    expectPearl(darkComplete);
    expect(darkComplete.width).toBeGreaterThan(darkAppearing.width + 4);
    const darkReveal = darkAppearing.diagonalContrast.map((contrast, i) => contrast / darkComplete.diagonalContrast[i]);
    expect(darkReveal[0]).toBeGreaterThan(0.1);
    expect(darkReveal[0]).toBeLessThan(0.8);
    expect(darkReveal[0]).toBeGreaterThan(darkReveal[1] + 0.3);

    try {
      await setMedia('p3', 'reduce');
      await visit(page, '/');
      expect(await page.evaluate(() => matchMedia('(color-gamut: p3)').matches)).toBe(true);
      await ready();
      const wide = await pixels();
      expectPearl(wide);
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(wide);
      await page.setViewportSize({ width: 390, height: 300 });
      await stage.scrollIntoViewIfNeeded();
      const touchBox = await control.boundingBox();
      const scrollBefore = await page.evaluate(() => scrollY);
      const x = touchBox.x + touchBox.width / 2, y = touchBox.y + touchBox.height / 2;
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
      try {
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y, id: 0 }] });
        for (const distance of [20, 40, 80]) {
          await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y - distance, id: 0 }] });
        }
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
        await page.clock.runFor(32);
        expect(await page.evaluate(() => scrollY)).toBeGreaterThan(scrollBefore);
      } finally {
        await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: false });
      }
    } finally {
      await cdp.send('Emulation.setEmulatedMedia', { features: [] });
      await cdp.detach();
    }
    expect(errors).toEqual([]);
  }));
}
