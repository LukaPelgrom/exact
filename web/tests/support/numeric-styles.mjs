import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export function numericStyles(build, publish, visit) {
  test('numeric styles reject unknown units and keep the last valid width', async () => {
    const source = readFileSync(new URL('../numeric-lengths.contract.in', import.meta.url), 'utf8');
    const { result } = build('bad-unit', source.replace('width=size', 'display="grid" grid-template-columns=\`\${size}qu 1fr\`'), false);
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString() + result.stderr.toString()).toContain('grid-template-columns needs numeric slots');
    const unknown = build('bad-length-unit', source.replace('width=pct(size + delta)', 'width=\`\${size}qu\`'), false).result;
    expect(unknown.exitCode).toBe(1);
    expect(unknown.stdout.toString()).toContain('numeric slot followed by px, %, em, rem or a viewport unit');
    await visit(publish('numeric-domain', source, false), async (page, url) => {
      await page.goto(url.href);
      const widths = () => page.getByTestId(/^(box|percent|calc|remaining|choice|columns|slider|meter)$/)
        .evaluateAll(nodes => nodes.map(node => node.getBoundingClientRect().width));
      const initial = [25, 50, 50, 170, 50, 70, 48, 50, 100];
      expect(await widths()).toEqual(initial);
      for (const label of ['Invalid', 'Overflow', 'Invalid percentage', 'Invalid gap', 'Invalid span', 'No columns']) {
        await page.getByRole('button', { name: label, exact: true }).click();
        expect(await widths(), label).toEqual(initial);
      }
      await page.getByText('Collapse').click();
      expect(await page.getByTestId('columns').evaluate(node => node.getBoundingClientRect().width)).toBe(5);
      await page.getByText('Recover').click();
      expect(await widths()).toEqual([75, 150, 100, 120, 150, 151.25, 148, 150, 100]);
      expect(await page.getByTestId('root').evaluate(node => node.getBoundingClientRect().height / innerHeight)).toBeCloseTo(0.75, 3);
    });
  });

  test('numeric styles project a shared transform and keyed resource values', async () => {
    const { result, out } = build('graph', `type Point = { x: number }
component App:
  resource points = load() as shape Point[] else empty()
  view:
    column translate="10px 2px":
      for item, i in points key=i:
        column translate=\`\${item.x}px 2px\` scale=0.5 flex-grow=item.x testId="point":
          svg width=10 height=10:
            rect width=10 height=10
          button "Node"
`, false, { 'app.ts': 'export function load() { return [{ x: 0.5 }, { x: 20.25 }]; }' });
    expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
    await visit(readFileSync(join(out, 'index.html'), 'utf8'), async (page, url) => {
      await page.goto(url.href);
      const point = page.getByTestId('point').last();
      await point.waitFor({state: 'attached'});
      expect(await point.evaluate(n => [n.style.translate, getComputedStyle(n).scale, n.style.flexGrow, getComputedStyle(n.parentElement).translate]))
        .toEqual(['20.25px 2px', '0.5', '20.25', '10px 2px']);
    }, path => path.endsWith('.mjs') ? new Response(Bun.file(join(out, path))) : undefined);
  });

  test('numeric styles keep keyed controls mounted across fractional positions', async () => {
    const html = publish('numeric', `component App:
  state x = -8.5
  state size = 100
  state zoom = 1
  action step:
    x = x + 0.5
    size = size + 1
    zoom = 0.75
  view:
    column:
      button "Step" press=step
      column position="relative" width=size scale=zoom translate=\`\${x}px 2px\` testId="graph":
        for item, i in range(2) key=i:
          button "Node" position="absolute" left=x flex-grow=zoom testId="node"
      view display="grid" grid-template-columns=\`\${size}px 1fr\` testId="grid"
`, false);
    await visit(html, async (page, url) => {
      await page.goto(url.href);
      const node = await page.getByTestId('node').last().elementHandle();
      expect(await node.evaluate(n => n.style.left)).toBe('-8.5px');
      await page.getByText('Step').evaluate(n => {
        for (let i = 0; i < 20; i++) n.click();
      });
      expect(await node.evaluate(n => [n.isConnected, n.style.left, n.style.flexGrow])).toEqual([true, '1.5px', '0.75']);
      expect(await page.getByTestId('graph').evaluate(n => [n.style.width, n.style.scale, n.style.translate]))
        .toEqual(['120px', '0.75', '1.5px 2px']);
      expect(await page.getByTestId('grid').evaluate(n => n.style.gridTemplateColumns)).toBe('120px 1fr');
    });
  });
}
