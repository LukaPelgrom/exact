import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { decodePng } from '../../../tools/browser/png.mjs';

const pages = `routes nav:
  home "/":
    detail "/detail"

component App:
  action showDetail(url: string):
    nav = push(nav, url)
  action returnHome:
    nav = back(nav)
  view:
    main navigationKey=top(nav).id.toString() width="100%" height="100%":
      for entry in stack(nav) key=entry.id:
        if entry.name == "home":
          column navigationKey=entry.id.toString() position="absolute" inset=0 background-color="light-dark(#114488, #113355)":
            h1 "Home"
            button "Open" press=showDetail("/detail")
        if entry.name == "detail":
          column navigationKey=entry.id.toString() position="absolute" inset=0 background-color="light-dark(#ffaa33, #774400)" testId="detail":
            h1 "Detail"
            button "Return" press=returnHome
`;
const actions = pages.slice(0, pages.indexOf('    main'));
const shared = actions + `    column:
      h1 top(nav).name
      button "Open" press=showDetail("/detail")
      button "Another" press=showDetail("/")
      button "Return" press=returnHome
`;
const manifest = (client_shell, transition) => ({
  'app.json': JSON.stringify({app:{id:'dev.exact.pages',name:'Pages'},web_routes:{client_shell,transition}})
});

// Hold capture until the next browser event has arrived.
function hold() {
  window.pending = [];
  document.startViewTransition = update => {
    const trip = {update,types:new Set(),ready:Promise.resolve(),finished:new Promise(() => {}),
      skipTransition() { this.skipped = true; }};
    pending.push(trip);
    return trip;
  };
}

export function routeSlides(build, visit, cli) {
  function run(out, check) {
    return visit(readFileSync(join(out,'index.html'),'utf8'), check, path =>
      path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
  }

  async function exercise(name, source, check) {
    const {result,out} = build('slide-'+name,source,false,manifest(true,'slide'));
    expect(result.exitCode, result.stdout.toString()).toBe(0);
    await run(out, async (page,url) => {
      await page.goto(url.href);
      await check(page,url);
    });
  }

  test('route slide requires a single web client stack', () => {
    for (const [name, source, shell] of [
      ['documents', pages, false],
      ['split', pages.replace('column navigationKey=', 'column navigationSplit=280 navigationKey='), true],
      ['modal', pages.replace('testId="detail"', 'navigationPresentation="modal" testId="detail"'), true],
      ['tabs', pages.replace('home "/":', 'tab home "/":'), true],
      ['other', pages.replace('push(nav, url)', 'go(nav, url)').replace('back(nav)', 'go(nav, "/")'), true],
      ['saved', pages.replace('component App:', 'component App:\n  state prior = nav')
        .replace('push(nav, url)', 'push(prior, url)').replace('back(nav)', 'back(prior)'), true],
    ]) {
      const {result, out} = build(name+'-slide', source, false, manifest(shell, 'slide'));
      const check = Bun.spawnSync([cli,'check','web',join(out,'../app.contract'),'--json']);
      for (const run of [check, result]) {
        expect(run.exitCode).toBe(1);
        expect(run.stdout.toString()).toContain('web_routes.transition');
      }
    }
    const {result, out} = build('plain-stack', pages, false, manifest(true));
    expect(result.exitCode, result.stdout.toString()).toBe(0);
    const html = readFileSync(join(out,'index.html'),'utf8');
    const script = html.match(/src="\/(assets\/session\.[^"]+)"/)[1];
    expect(html).not.toContain('::view-transition');
    expect(readFileSync(join(out,script),'utf8')).not.toContain('startViewTransition');
  });

  test('route slide requires a standalone document', () => {
    const {result,out} = build('slide-stack',pages,false,manifest(true,'slide'));
    expect(result.exitCode, result.stdout.toString()).toBe(0);
    expect(readFileSync(join(out,'index.html'),'utf8')).not.toContain('\n:root:active-view-transition-type');
    for (const flags of [['--fragment','pane'],['--embed']]) {
      const attempt = Bun.spawnSync([cli,'--static-web','build',join(out,'..'),'--out',out+flags[0],'--json',...flags]);
      expect(attempt.exitCode).toBe(1);
      expect(attempt.stdout.toString()).toContain('web_routes.transition');
    }
  });

  test('route slide explains how to bind a shared action directly', () => {
    const source = actions + `    column:
      Move(visit=showDetail("/detail"))
      Move(visit=returnHome)
component Move(visit: action()):
  view:
    button "Move" press=visit
`;
    const {result} = build('slide-props',source,false,manifest(true,'slide'));
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain('bind a button directly');
  });

  test('route slide cancels a pending capture on page exit or a newer traversal', async () => {
    await exercise('cancel', pages, async page => {
      await page.evaluate(hold);
      const state = await page.evaluate(async () => {
        const open = document.querySelector('button');
        open.click();
        dispatchEvent(new PageTransitionEvent('pagehide',{persisted:true}));
        const [exit] = pending;
        exit.update();
        const afterExit = location.pathname;
        dispatchEvent(new PageTransitionEvent('pageshow',{persisted:true}));
        const supports = CSS.supports;
        CSS.supports = () => false;
        open.click();
        CSS.supports = supports;
        const immediate = [location.pathname,pending.length];
        if (!navigation.canGoBack) return immediate;
        await navigation.back().finished;
        await navigation.forward().finished;
        const [,back,forward] = pending;
        back.update();
        const detail = document.querySelector('[data-testid=detail]');
        forward.update();
        return [exit.skipped,afterExit,immediate,back.skipped,detail?.isConnected,location.pathname];
      });
      expect(state).toEqual([true,'/',['/detail',1],true,true,'/detail']);
    });
  });

  test('route slide commits the pressed visit before browser Back', async () => {
    await exercise('back', shared, async page => {
      await page.evaluate(hold);
      expect(await page.evaluate(async () => {
        const [open,another] = document.querySelectorAll('button');
        open.click();
        pending[0].update();
        another.click();
        const arrived = new Promise(resolve => addEventListener('popstate',resolve,{once:true}));
        history.back();
        await arrived;
        for (const trip of pending) trip.update();
        return [navigation.currentEntry.index,document.querySelector('h1').textContent,
          navigation.entries().map(e => new URL(e.url).pathname)];
      })).toEqual([1,'detail',['/','/detail','/']]);
    });
  });

  test('route slide settles a browser arrival before a cache return', async () => {
    await exercise('cache', pages, async page => {
      await page.evaluate(hold);
      expect(await page.evaluate(async () => {
        document.querySelector('button').click();
        pending[0].update();
        await navigation.back().finished;
        dispatchEvent(new PageTransitionEvent('pagehide',{persisted:true}));
        dispatchEvent(new PageTransitionEvent('pageshow',{persisted:true}));
        return [location.pathname,!!document.querySelector('[data-testid=detail]')];
      })).toEqual(['/',false]);
    });
  });

  test('route slide commits once if capture finishes before the callback', async () => {
    await exercise('early', shared, async page => {
      expect(await page.evaluate(async () => {
        let late;
        document.startViewTransition = update => {
          late = update;
          return {types:new Set(),ready:Promise.resolve(),finished:Promise.resolve(),skipTransition() {}};
        };
        document.querySelector('button').click();
        await Promise.resolve();
        const path = location.pathname;
        late();
        return [path,navigation.entries().length];
      })).toEqual(['/detail',2]);
    });
  });

  test('route slide preserves focus and scroll across a skipped visit at the same URL', async () => {
    const source = shared + `      scroll width=320 height=150 overflow="auto" testId="scroll":
        text "Tall" height=1200 min-height=1200
`;
    await exercise('again', source, async page => {
      await page.evaluate(hold);
      expect(await page.evaluate(async () => {
        const [open,another,back] = document.querySelectorAll('button');
        const scroll = document.querySelector('[data-testid=scroll]');
        for (const button of [open,another,open]) {
          button.focus();
          scroll.scrollTop = 333;
          button.click();
          pending.at(-1).update();
          await new Promise(requestAnimationFrame);
        }
        back.focus();
        scroll.scrollTop = 111;
        await navigation.traverseTo(navigation.entries()[1].key).finished;
        await navigation.back().finished;
        pending.at(-1).update();
        await navigation.forward().finished;
        pending.at(-1).update();
        await new Promise(requestAnimationFrame);
        return [document.activeElement.textContent,scroll.scrollTop];
      })).toEqual(['Another',333]);
    });
  });

  test('route slide drops ordinary presses from covered and retired panes', async () => {
    const source = pages.replace('component App:', 'component App:\n  state count = 0\n  action add:\n    count = count + 1')
      .replaceAll(/h1 "(Home|Detail)"/g, 'h1 count.toString()\n            button "Add" press=add');
    await exercise('stale', source, async page => {
      const counts = await page.evaluate(() => {
        function press(pane) {
          const [add,move] = pane.querySelectorAll('button');
          move.click();
          if (pane === document) {
            const text = document.createTreeWalker(add,NodeFilter.SHOW_TEXT).nextNode();
            text.dispatchEvent(new MouseEvent('click',{bubbles:true,cancelable:true}));
          } else add.click();
          return [add.isConnected,!!add.closest('[inert]'),document.querySelector('h1:not([inert] *)').textContent];
        }
        const covered = press(document);
        const retired = press(document.querySelector('[data-testid=detail]'));
        return [covered,retired];
      });
      expect(counts).toEqual([[true,true,'0'],[false,false,'0']]);
    });
  });

  test('route slide drops a second press disabled by the first', async () => {
    const source = actions + `    column:
      h1 top(nav).name
      button "Open" disabled=(top(nav).name == "detail") press=showDetail("/detail")
`;
    await exercise('disabled', source, async page => {
      expect(await page.evaluate(() => {
        const open = document.querySelector('button');
        open.click();
        const first = document.activeViewTransition;
        open.click();
        return [open.disabled,location.pathname,!!document.activeViewTransition && document.activeViewTransition !== first];
      })).toEqual([true,'/detail',false]);
    });
  });

  test('route slide preserves a second press from a shared control before capture', async () => {
    const source = actions + `    column:
      h1 top(nav).name
      button "Open" press=showDetail("/detail")
      button "Return" press=returnHome
`;
    await exercise('shared', source, async (page,url) => {
      const positions = await page.evaluate(async () => {
        const [open,back] = document.querySelectorAll('button');
        open.click();
        back.click();
        await document.activeViewTransition?.finished;
        return navigation.entries().map(e => new URL(e.url).pathname);
      });
      expect(positions).toEqual(['/','/detail']);
      await page.waitForURL(url.href);
      expect(await page.getByRole('heading').textContent()).toBe('home');
    });
  });

  test('an action with another write interrupts a route slide and commits immediately', async () => {
    const source = pages.replace('component App:', 'component App:\n  state count = 0')
      .replace('nav = back(nav)', 'count = count + 1\n    nav = back(nav)')
      .replace('h1 "Home"', 'h1 count.toString()');
    await exercise('count', source, async page => {
      const state = await page.evaluate(async () => {
        document.querySelector('button').click();
        const trip = document.activeViewTransition;
        await trip.ready;
        for (const a of document.getAnimations()) a.pause();
        document.querySelector('[data-testid=detail] button').click();
        return [document.querySelector('h1').textContent, !!document.activeViewTransition];
      });
      expect(state).toEqual(['1',false]);
    });
  });

  for (const dev of [false,true]) test(`route slide releases the departing visit at commit (dev=${dev})`, async () => {
    const {result,out} = build('slide-'+dev, pages, dev, manifest(true, 'slide'));
    expect(result.exitCode, result.stdout.toString()).toBe(0);
    const check = host => Bun.spawnSync([cli,'check',host,join(out,'../app.contract'),'--json']);
    if (!dev) {
      expect(check('web').exitCode).toBe(0);
      const native = check('android');
      expect(native.exitCode).toBe(1);
      expect(native.stdout.toString()).toContain('web_routes.transition');
    }
    await run(out, async (page,url) => {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.setViewportSize({width:320,height:240});
      await page.emulateMedia({colorScheme:'light',reducedMotion:'no-preference'});
      await page.goto(url.href);
      await page.evaluate(() => {
        window.original = document;
        window.trips = [];
        const start = document.startViewTransition.bind(document);
        document.startViewTransition = update => {
          const trip = start(update);
          trips.push(trip);
          trip.ready.then(() => {
            for (const a of document.getAnimations()) {
              a.pause();
              a.currentTime = a.effect.getTiming().duration / 4;
            }
          }, () => {});
          return trip;
        };
      });
      const open = () => page.getByRole('button',{name:'Open'}).click();
      // A captured root takes no pointer hits. A key can interrupt the slide.
      const back = () => page.getByRole('button',{name:'Return'}).press('Enter');
      async function settled(detail) {
        const path = detail ? '/detail' : '/';
        await page.waitForURL(new URL(path,url).href);
        await page.getByRole('heading',{name:detail ? 'Detail' : 'Home'}).waitFor();
        expect(await page.getByTestId('detail').count()).toBe(+detail);
        expect(await page.getByRole('button').allTextContents()).toEqual([detail ? 'Return' : 'Open']);
        expect(await page.evaluate(() => [document === original,navigation.currentEntry.index,
          navigation.currentEntry.getState().router.stack.map(row => row[2])]))
          .toEqual([true,+detail,detail ? ['/','/detail'] : ['/']]);
      }
      await settled(false);
      for (const [index, move] of [open,back,() => page.goForward(),() => page.goBack()].entries()) {
        await move();
        await settled(index % 2 === 0);
        expect(await page.evaluate(() => trips.length)).toBe(index+1);
        await page.evaluate(() => trips.at(-1).ready.then(() => {}));
        // A quarter of the way in, the detail covers less than half the
        // screen on push and more than half on pop.
        const {data} = decodePng(await page.screenshot({clip:{x:0,y:180,width:320,height:1}}));
        const rgb = x => [...data.slice(x*4,x*4+3)];
        const home = [17,68,136], detail = [255,170,51];
        expect([rgb(15),rgb(160),rgb(305)]).toEqual([home,index%2 ? detail : home,detail]);
        if (index % 2) {
          await page.locator('button:focus').waitFor();
          expect(await page.locator('button:focus').textContent()).toBe('Open');
        }
        // Interrupt the first push with Back and the last pop with reduced motion.
        if (index === 1 || index === 2) await page.evaluate(async () => {
          for (const a of document.getAnimations()) a.finish();
          await trips.at(-1).finished;
        });
      }
      await page.emulateMedia({reducedMotion:'reduce'});
      await page.evaluate(() => trips.at(-1).finished);
      await open();
      await settled(true);
      await page.emulateMedia({reducedMotion:'no-preference'});
      expect(await page.evaluate(() => trips.length)).toBe(4);
      // A second press before capture forces the pending update to run once.
      await page.getByRole('button',{name:'Return'}).evaluate(el => {
        el.click();
        el.click();
      });
      await settled(false);
      await page.evaluate(() => trips.at(-1).finished);
      expect(await page.evaluate(() => trips.length)).toBe(5);
      await page.evaluate(() => {document.startViewTransition = () => {throw Error('capture failed')};});
      await open();
      await settled(true);
      await page.evaluate(() => {document.startViewTransition = undefined;});
      await back();
      await settled(false);
      expect(errors).toEqual([]);
    });
  });
}
