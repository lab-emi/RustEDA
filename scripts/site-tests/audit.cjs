#!/usr/bin/env node
// SPDX-License-Identifier: Apache-2.0
// Local-only Chromium checks for the exact publication tree. No remote browser or analytics.
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const { chromium } = require('playwright-core');
const root = path.resolve(__dirname, '../..');
const pilot = process.argv.includes('--zensical');
// The standalone comparison supplies the exact file list from its temporary build.
const trial = process.argv.includes('--standalone') ? JSON.parse(fs.readFileSync(0, 'utf8')) : null;
const site = path.resolve(root, trial?.site || process.env.SITE_DIR || (pilot ? '.work/docs-zensical' : '.work/docs-site'));
const publication = require('../../facts/publication.json');
const pages = publication.files.filter(f => f.kind === 'page').map(f => f.url.replace(/index\.html$/, ''));
const prefix = trial ? '/' + trial.module + '/' : '/RustEDA/';
const all = process.argv.includes('--full');
const capture = process.argv.includes('--capture');
const out = path.join(root, pilot ? '.work/zensical-checks' : '.work/site-checks');
const types = {
  '.html': 'text/html; charset=utf-8', '.js': 'application/javascript', '.css': 'text/css',
  '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png',
  '.woff2': 'font/woff2', '.gif': 'image/gif'
};
const files = new Set(trial ? trial.files : publication.files.map(f => f.url || f.destination)
  .concat(Object.keys(publication.redirects), Object.keys(pilot ? publication.zensical.theme_assets : publication.theme_assets),
    Object.keys(publication.generated)));
if (pilot) files.add('search.json');

const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://localhost');
  const rel = decodeURIComponent(url.pathname.slice(prefix.length)) + (url.pathname.endsWith('/') ? 'index.html' : '');
  if (!url.pathname.startsWith(prefix) || !files.has(rel) || !path.resolve(site, rel).startsWith(site + path.sep) ||
      !fs.existsSync(path.join(site, rel))) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader('Content-Type', types[path.extname(rel)] || 'application/octet-stream');
  fs.createReadStream(path.join(site, rel)).pipe(res);
});

const problems = [];
let visited = 0, audits = 0, searches = 0, tableScrolls = 0, bookmarks = 0, tallest = 0, minLabel = Infinity;
function issue(where, problem, detail) {
  problems.push({ where, problem, detail });
  if (problems.length < 12) console.error(where, problem, JSON.stringify(detail).slice(0, 330));
}

async function checkCharts(page, where, width) {
  const stats = await page.evaluate(async () => {
    const charts = [];
    for (const img of document.querySelectorAll('article img[src$=".svg"]')) {
      if (!/rusteda-(ecosystem|rtl2gds-flow|amdahl-breakdown)\.svg$/.test(img.src)) continue;
      const source = await (await fetch(img.src)).text();
      const svg = new DOMParser().parseFromString(source, 'image/svg+xml').documentElement;
      const w = img.getBoundingClientRect().width;
      svg.style.cssText = 'position:fixed;left:0;top:0;width:' + w + 'px;height:auto;visibility:hidden';
      document.body.appendChild(svg);
      const scale = svg.getScreenCTM().a;
      const labels = [...svg.querySelectorAll('text')];
      const box = svg.viewBox.baseVal;
      const bad = labels.filter((node, i) => {
        const a = node.getBBox();
        return a.x < 0 || a.y < 0 || a.x + a.width > box.width || a.y + a.height > box.height ||
          labels.slice(0, i).some(other => {
            const b = other.getBBox();
            return Math.min(a.x+a.width, b.x+b.width) > Math.max(a.x, b.x) &&
              Math.min(a.y+a.height, b.y+b.height) > Math.max(a.y, b.y);
          });
      }).map(node => node.textContent);
      charts.push({ name: img.getAttribute('src'), width: w, bad,
        font: Math.min(...labels.map(n => parseFloat(getComputedStyle(n).fontSize) * scale)) });
      svg.remove();
    }
    return charts;
  });
  for (const chart of stats) {
    if (width === 390) minLabel = Math.min(minLabel, chart.font);
    if (chart.bad.length || !chart.font || (width === 390 && chart.font < 11)) issue(where, 'chart', chart);
  }
}

async function checkKeys(page, where) {
  await page.evaluate(() => document.activeElement.blur());
  const reached = [];
  let drawer = false;
  for (let i=0; i<70 && reached.length < 2; i++) {
    await page.keyboard.press('Tab');
    if (await page.locator('.eda-menu:focus').count()) {
      drawer = true;
      await page.keyboard.press('Enter');
      if (!await page.locator('.md-sidebar--primary a:focus').count()) issue(where, 'open drawer', []);
      await page.keyboard.press('Escape');
      if (!await page.locator('.eda-menu:focus[aria-expanded="false"]').count()) issue(where, 'close drawer', []);
      if (trial) return;
    }
    const active = await page.evaluate(() => {
      const a = document.activeElement;
      if (!a.matches('a.md-button')) return null;
      const style = getComputedStyle(a);
      const box = a.getBoundingClientRect();
      return { title: a.textContent, focused: a.matches(':focus-visible') && style.outlineStyle !== 'none'
        && parseFloat(style.outlineWidth) >= 2 && box.left >= 0 && box.right <= innerWidth };
    });
    if (active) reached.push(active);
  }
  if (page.viewportSize().width < 1000 && !drawer) issue(where, 'unreachable navigation menu', []);
  if (trial) return;
  if (reached.length !== 2 || !reached.every(r => r.focused) || reached[0].title === reached[1].title)
    issue(where, 'keyboard', reached);
}

async function checkSearchStartup(page, origin, where) {
  // Enter a query before Material gets the index, then replace it without
  // sending a key release, as a paste from a context menu would do.
  let resume;
  const held = new Promise(resolve => { resume = resolve; });
  await page.route('**/search/search_index.json*', async route => {
    await held;
    await route.continue();
  }, { times: 1 });
  const input = page.locator('[data-md-component="search-query"]');
  try {
    await page.goto(origin + prefix, {waitUntil:'domcontentloaded'});
    await input.fill(trial ? trial.module : 'your first chip');
    if (!await input.evaluate(box => box.getAttribute('aria-busy') === 'true'
      && box.placeholder === document.querySelector('.md-search-result__meta').textContent.trim()))
      issue(where, 'missing search loading state', []);
  } finally {
    resume();
  }
  await page.locator('.md-search-result a[href]').first().waitFor({timeout: 6500});
  if (await input.getAttribute('aria-busy')) issue(where, 'search stuck loading', []);
  await input.fill('nomatchingdocumentxyzzy');
  await page.locator('.md-search-result__meta').filter({hasText:'No matching documents'}).waitFor({timeout: 6500});
}

async function checkSearch(page, origin, where) {
  await page.goto(origin + prefix);
  const query = page.locator('input[aria-label="Search"]:visible');
  if (pilot) await page.keyboard.press('/');
  else if (!await query.isVisible()) await page.locator('.md-header label[for="__search"]').click();
  await query.fill('your first chip');
  const link = page.locator(pilot ? 'a[role="option"][href*="/first-chip/"]'
    : '.md-search-result a[href*="/first-chip/"]').first();
  await link.click({timeout: 6500});
  await page.waitForURL(url => url.pathname === prefix + 'first-chip/', {timeout: 6500});
  const title = await page.locator('article h1').first().textContent();
  if (!title.includes('Your first chip')) issue(where, 'wrong search result', title);
  searches++;
}

async function checkSweep(page, where, width) {
  const sweeps = page.locator('#matched-input-clock-sweep ~ .md-typeset__scrollwrap table');
  const rows = await sweeps.evaluateAll(tables => tables.map(t => t.tBodies[0].rows.length));
  if (rows.length !== 12 || rows.some(n => n !== 9)) issue(where, 'missing sweep rows', rows);
  if (width > 390) return;
  await page.locator('article a[href$="fair/results.json"]').last().focus();
  await page.keyboard.press('Tab');
  const active = page.locator('#matched-input-clock-sweep ~ .md-typeset__scrollwrap .md-typeset__table:focus');
  if (!await active.count()) return issue(where, 'unreachable table', []);
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => document.activeElement.scrollLeft > 0, null, {timeout: 2000});
  const view = await active.evaluate(async el => {
    el.scrollLeft = el.scrollWidth;
    await new Promise(resolve => requestAnimationFrame(resolve));
    const box = el.getBoundingClientRect();
    const row = el.querySelector('tbody tr');
    const first = row.cells[0].getBoundingClientRect();
    const last = row.cells[row.cells.length - 1].getBoundingClientRect();
    return { focus: el.matches(':focus-visible') && parseFloat(getComputedStyle(el).outlineWidth) >= 2,
      visible: first.left >= box.left && first.right <= last.left && last.right <= box.right + 1 };
  });
  if (!view.focus || !view.visible) issue(where, 'scrolling table', view);
  tableScrolls++;
}

async function checkBookmarks(page, base) {
  for (const [old, dest] of Object.entries(publication.redirects)) {
    // Exercise both old directory URLs and the three HTML downloads.
    await page.goto(base + old.replace(/index\.html$/, '') + '#old-heading');
    await page.waitForURL(base + dest, {timeout: 5000});
    const result = await page.evaluate(async () => {
      await document.fonts.ready;
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const target = document.querySelector('article a[href]:target');
      if (!target) return 'missing source';
      const rects = [...target.getClientRects()].filter(r => r.width > 0);
      if (!rects.length || rects.some(r => r.right > innerWidth || r.left < 0 ||
          !target.contains(document.elementFromPoint(r.left + 2, r.top + r.height / 2))))
        return 'source hidden or off screen';
      if (getComputedStyle(target).outlineStyle === 'none') return 'missing highlight';
      if (!(target.querySelector('span')?.getBoundingClientRect().width > 1)) return 'missing module';
      return null;
    });
    if (result) issue(old, result, dest);
    bookmarks++;
  }
}

async function run(browser, origin, width, color, scale) {
  const context = await browser.newContext({ viewport: {width, height: scale === 2 ? 450 : 860},
    colorScheme: color, reducedMotion: 'reduce', deviceScaleFactor: scale });
  await context.route('**/*', route => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    return route.abort();
  });
  const page = await context.newPage();
  let where;
  page.on('pageerror', e => issue(where, 'page error', e.message));
  page.on('response', r => { if (!r.ok()) issue(where, 'resource', [r.url(), r.status()]); });
  const sample = ['', 'flows/', 'benchmarks/', 'comparisons/', 'verification/', 'agents/contracts/', 'first-chip/', 'modules/'];
  // The suite's Zensical build also exports the legacy index for clients.
  // Its search UI reads search.json and is exercised by checkSearch.
  if (!pilot && width === 1440 && color === 'light' && files.has('search/search_index.json')) {
    where = 'search startup';
    await checkSearchStartup(page, origin, where);
  }
  if (!trial && all && width === 390 && color === 'light') await checkBookmarks(page, origin + prefix);
  const routes = trial ? trial.routes : (all && scale === 1 ? pages : sample);
  for (const route of routes) {
    where = [color, width, scale, route || '/'].join(' ');
    await page.goto(origin + prefix + route);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    const home = !trial && route === '';
    const report = trial && route.endsWith('.html');
    const layout = await page.evaluate(() => {
      const box = document.documentElement;
      const actions = [...document.querySelectorAll('a.md-button')].map(a => a.getBoundingClientRect());
      const overlap = actions.some((a,i) => actions.slice(i+1).some(b =>
        Math.min(a.right,b.right)>Math.max(a.left,b.left) && Math.min(a.bottom,b.bottom)>Math.max(a.top,b.top)));
      const moving = document.getAnimations().filter(a => a.playState === 'running').length;
      const clipped = [...document.querySelectorAll('.eda-home table, .eda-home code, .eda-home .md-typeset__table')]
        .some(el => el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0);
      const tables = [...document.querySelectorAll('article table:not([class])')].filter(table => {
        const viewport = table.parentElement;
        const wide = viewport.scrollWidth > viewport.clientWidth + 1;
        return table.scrollWidth > table.clientWidth + 1 || (wide && (
          getComputedStyle(viewport).overflowX !== 'auto' || viewport.tabIndex !== 0 ||
          !viewport.getAttribute('aria-label')));
      }).map(table => table.querySelector('th')?.textContent);
      return { w: box.scrollWidth, h: box.scrollHeight, overlap, moving, clipped, tables,
        article: !!document.querySelector('article h1'), theme: document.body.dataset.mdColorScheme,
        images: [...document.querySelectorAll('article img')].filter(i => i.loading !== 'lazy' && !i.naturalWidth)
          .map(i => i.getAttribute('src')) };
    });
    visited++;
    if (home) tallest = Math.max(layout.h, tallest);
    if (layout.w > width || layout.images.length || layout.overlap || layout.moving || layout.tables.length ||
        (!report && (!layout.article || layout.theme !== (color === 'dark' ? 'slate' : 'default'))) ||
        (home && (layout.clipped || layout.h >= 6000)))
      issue(where, 'layout', layout);
    if (!trial && sample.includes(route)) await checkCharts(page, where, width);
    if (home && capture) await page.screenshot({path: path.join(out, color + '-' + width + '.png'), fullPage:true});
    if (trial || home || (all && width === 1440) || (width === 390 && sample.includes(route))) {
      audits++;
      await page.addScriptTag({path:require.resolve('axe-core/axe.min.js')});
      const violations = await page.evaluate(async () => {
        const result = await axe.run({runOnly: {type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}});
        return result.violations.map(v => ({id:v.id, nodes:v.nodes.map(n => [n.target, n.failureSummary])}));
      });
      for (const v of violations) issue(where, v.id, v.nodes);
    }
    if (!trial && route === 'comparisons/') await checkSweep(page, where, width);
    if (trial && route === '' && width === 390) await checkKeys(page, where);
    if (home) {
      await checkKeys(page, where);
      await checkSearch(page, origin, where);
    }
  }
  await context.close();
}

async function main() {
  if (!trial) fs.mkdirSync(out, {recursive:true});
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const origin = 'http://127.0.0.1:' + server.address().port;
  const browser = await chromium.launch({channel:'chrome', headless:true});
  try {
    for (const color of ['light', 'dark']) {
      // A 1440-pixel screen at 200% page zoom has a 720 CSS-pixel viewport.
      for (const width of (trial ? [390, 1440] : [390, 320, 1440, 720]))
        await run(browser, origin, width, color, width === 720 ? 2 : 1);
    }
    if (trial) {
      if (!visited || visited !== 4 * trial.routes.length || audits !== visited) issue(prefix, 'incomplete run', []);
      console.log(JSON.stringify({module:trial.module, visited, audits, failures:problems.length}));
      if (problems.length) process.exitCode = 1;
      return;
    }
    if (!Number.isFinite(minLabel)) issue('charts', 'missing diagrams', []);
    const summary = { browser:browser.version(), visited, audits, searches, tableScrolls, bookmarks, tallest, minLabel,
      failures:problems.length };
    console.log(JSON.stringify(summary));
    fs.writeFileSync(path.join(out, 'report.json'), JSON.stringify({summary, problems}, null, 2));
    if (problems.length) process.exitCode = 1;
  } finally { await browser.close(); }
}

main().catch(e => { console.error(e); process.exitCode=1; }).finally(() => server.close());
