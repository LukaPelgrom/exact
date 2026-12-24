import {afterAll, expect, test} from 'bun:test';
import {observedBrowser} from './observed-browser.mjs';
import {activateLoaded, activationScript, publications, site} from './sites.mjs';
import {contract} from './shapes.mjs';

const docs = new Map();
function publication(name, doc, mode, source) {
  const key = name+'-'+doc;
  if (!docs.has(key)) docs.set(key, publications({[key]:source}));
  return docs.get(key).dirs.get(key+'/'+mode);
}
afterAll(() => { for (const doc of docs.values()) doc.close(); });

const pressed = `component App:
  state heard = ""
  action photo:
    heard = \`\${heard}photo \`
  action press:
    heard = \`\${heard}press \`
  action missing(message: string):
    heard = \`\${heard}\${message}\`
  view:
    column:
      image "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7" alt="" load=photo
      button "Press" press=press testId="press"
      image "/late.svg" alt="" load=photo error=missing
      text heard testId="heard"
`;
// The same view in an app whose documents share modules.
const share = source => `source lines(id: string) -> string[]:
  url "https://rows.example/lines/{id}"

routes nav:
  home "/"
  page "/page/:id"

` + source.replace('  action ', '  resource read = lines(top(nav).params.id) when top(nav).name == "page"\n  action ') + `      link "Page" href="/page/1"
      for line in read key=line:
        text line
`;
const edited = `component App:
  state heard = ""
  state draft = ""
  action edit(value: string):
    draft = value
  action missing(message: string):
    heard = \`\${heard}\${draft};\`
  view:
    column:
      input value=draft input=edit aria-label="Draft" testId="draft"
      image "/late.svg" alt="" error=missing
      text heard testId="heard"
`;
// The image's action disables the first control and removes the second.
const locked = `component App:
  state locked = false
  state first = false
  state second = false
  state pressed = false
  action missing(message: string):
    locked = true
  action check(value: bool):
    first = value
  action pick(value: bool):
    second = value
  action press:
    pressed = true
  view:
    column:
      image "/late.svg" alt="" error=missing
      input type="checkbox" checked=first change=check disabled=locked aria-label="First"
      if !locked:
        input type="checkbox" checked=second change=pick aria-label="Second"
      button "Press" press=press testId="press"
      text (locked ? \`\${first} \${second}\` : "") testId="heard"
`;
// A text field gives the page the other replay.
const beside = locked.replace('  action missing', '  state draft = ""\n  action edit(value: string):\n    draft = value\n  action missing') +
  '      input value=draft input=edit aria-label="Draft"\n';
// The image's action closes two text fields after a press.
const closed = `component App:
  state locked = false
  state first = ""
  state second = ""
  state pressed = false
  action missing(message: string):
    locked = true
  action write(value: string):
    first = value
  action note(value: string):
    second = value
  action press:
    pressed = true
  view:
    column:
      image "/late.svg" alt="" error=missing
      input value=first input=write disabled=locked aria-label="First"
      if !locked:
        input value=second input=note aria-label="Second"
      button "Press" press=press testId="press"
      text (locked ? \`\${pressed} \${first} \${second}\` : "") testId="heard"
`;
const sent = `component App:
  state heard = ""
  state draft = ""
  action edit(value: string):
    draft = value
  action send:
    heard = \`\${heard}send \${draft};\`
  action press:
    heard = \`\${heard}press;\`
  action photo:
    heard = \`\${heard}photo \${draft};\`
  action missing(message: string):
    heard = \`\${heard}\${message} \${draft};\`
  view:
    column:
      image "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7" alt="" load=photo
      input value=draft input=edit submit=send aria-label="Draft" testId="draft"
      button "Press" press=press testId="press"
      image "/late.svg" alt="" error=missing
      text heard testId="heard"
`;
// A photo fills the field before a held press reads it.
const filled = sent.replace('  action missing', '    draft = "image"\n  action missing')
  .replace('press;', 'press ${draft};');
// A draft takes the image away.
const taken = `component App:
  state heard = ""
  state draft = ""
  action edit(value: string):
    draft = value
  action press:
    heard = \`\${heard}press;\`
  action missing(message: string):
    heard = \`\${heard}\${message}\${draft};\`
  view:
    column:
      input value=draft input=edit aria-label="Draft" testId="draft"
      button "Press" press=press testId="press"
      image (draft == "" ? "/late.svg" : "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7") alt="" error=missing
      text heard testId="heard"
`;
const icon = share(taken.replace('button "Press" press=press testId="press"', `button aria-label="Press" press=press testId="press":
        svg width=40 height=24:
          path d="M0 0H40V24H0Z" fill="currentColor"`));
// An initial read on a large page defers activation until a later task.
const deferred = share(pressed.replace(/      image "data:.*\n      button .*\n/, ''))
  .replace('lines(top(nav).params.id) when top(nav).name == "page"', 'lines(top(nav).name)') +
  '      text "."\n'.repeat(1200);
const click = page => page.getByTestId('press').click();
const press = async page => {
  await page.waitForFunction(has, 'img load');
  await click(page);
};
const write = async page => {
  for (const name of ['First','Second']) await page.getByLabel(name).press('k');
};
const type = (...keys) => async page => {
  for (const key of keys) await page.getByTestId('draft').press(key);
};
const checks = (...names) => async page => {
  for (const name of names) await page.getByLabel(name).click();
};
// A browser restores a field without an event.
const restore = page => page.getByTestId('draft').evaluate(n => { n.value = 'a'; });
const player = `component App:
  state paused = true
  state heard = ""
  action played:
    paused = false
    heard = \`\${heard}play;\`
  action stopped:
    paused = true
    heard = \`\${heard}pause;\`
  view:
    column:
      video src="/sound.wav" loop=true muted=true paused=paused play=played pause=stopped playbackVisibilityThreshold=0.5 testId="player"
      text heard testId="heard"
      box height=3000
`;
// It starts by itself, and a button plays or stops it.
const automatic = player.replace('loop=true', 'loop=true autoplay=true').replace(' playbackVisibilityThreshold=0.5', '')
  .replace('  view:', '  action press:\n    paused = !paused\n  view:')
  .replace('      text heard', '      button "Play" press=press testId="press"\n      text heard');
const automatics = {
  both: automatic,
  typing: automatic.replace('  view:', '  state draft = ""\n  action edit(value: string):\n    draft = value\n  view:')
    .replace('      text heard','      input value=draft input=edit aria-label="Draft" testId="draft"\n      text heard'),
  starts: automatic.replace(' pause=stopped', ''),
  covered: automatic.replace('      video', '      column inert=true:\n        video'),
  // It hears of each start and of no stop.
  touched: automatic.replace(' autoplay=true', '').replace(' pause=stopped', ' playing=played'),
  // Another button takes another source and back.
  sources: automatic.replace('  state heard', '  state other = false\n  state heard').replace('"/sound.wav"', '(other ? "/sound.wav?2" : "/sound.wav")')
    .replace('  action press:', '  action next:\n    other = !other\n  action press:')
    .replace('      text heard', '      button "Next" press=next testId="next"\n      text heard'),
};
const stopped = `component App:
  state paused = false
  state at = 0
  state from = 0.1
  state place = 0
  state stream = "/sound.wav"
  state heard = ""
  action played:
    paused = false
    heard = \`\${heard}play;\`
  action stopped:
    paused = true
    heard = \`\${heard}pause;\`
  action moved(currentTime: number):
    at = currentTime
  action sought(currentTime: number):
    from = currentTime
  action switched(currentTime: number):
    if currentTime > 0:
      place = currentTime
      stream = "/sound.wav?2"
  view:
    column:
      video src="/sound.wav" muted=true paused=paused currentTime=at play=played pause=stopped timeupdate=moved testId="player"
      video src="/sound.wav" muted=true currentTime=from timeupdate=sought testId="sought"
      video src=stream muted=true currentTime=place timeupdate=switched testId="switched"
      text heard testId="heard"
`;
const chosen = `component App:
  state paused = true
  state at = 0
  state covered = false
  action played:
    paused = false
  action stopped:
    paused = true
  action moved(currentTime: number):
    at = currentTime
  action press:
    paused = true
    at = 0.4
  action cover:
    covered = !covered
  view:
    column:
      column inert=covered:
        video src="/sound.wav" loop=true muted=true paused=paused currentTime=at play=played pause=stopped timeupdate=moved testId="player"
      button "Stop" press=press testId="press"
      button "Cover" press=cover testId="cover"
      text (paused ? "stopped" : "plays") testId="heard"
`;
// Only metadata reaches an action. Its commands precede the person's pause and seek.
const onMetadata = `component App:
  state paused = true
  state at = 0
  state ready = false
  action start:
    paused = false
    at = 0.4
    ready = true
  view:
    column:
      video src="/sound.wav" loop=true muted=true paused=paused currentTime=at loadedmetadata=start testId="player"
      text (ready ? "ready" : "waiting") testId="heard"
`;
// A press gives three players another source, and the next one starts two and moves the third.
const several = `component App:
  state source = "/sound.wav"
  state paused = true
  state place = 0
  state at = 0
  state starts = 0
  action played:
    starts = starts + 1
  action moved(currentTime: number):
    at = currentTime
  action next:
    source = "/sound.wav?2"
  action press:
    paused = false
    place = 0.3
  view:
    column:
      video src=source loop=true muted=true paused=paused play=played testId="heard"
      video src=source loop=true muted=true paused=paused testId="silent"
      video src=source muted=true currentTime=place testId="sought"
      video src="/sound.wav" loop=true muted=true autoplay=true paused=true testId="automatic"
      audio src="/sound.wav" preload="none" currentTime=at timeupdate=moved
      button "Next" press=next testId="next"
      button "Play" press=press testId="press"
      text \`\${starts} \${at}\`
`;
// The page keeps the source that a press took. The row can also change what is above the player.
const stored = `component App:
  state source = "/sound.wav" persist
  state extra = false persist
  state heard = ""
  action played:
    heard = \`\${heard}play;\`
  action next:
    source = "/sound.wav?2"
    extra = true
  view:
    column:
      if extra:
        text "Extra"
      video src=source loop=true muted=true paused=false play=played testId="player"
      button "Next" press=next testId="next"
      text heard testId="heard"
`;
// A press before the script moves the player, someone plays it to its end, and a press moves it there.
const jumps = `component App:
  state at = 0
  action moved(currentTime: number):
    at = currentTime
  action go(place: number):
    at = place
  view:
    column:
      video src="/sound.wav" muted=true currentTime=at timeupdate=moved testId="player"
      button "Middle" press=go(0.25) testId="middle"
      button "End" press=go(0.5) testId="end"
      text \`\${at}\` testId="place"
`;
// Lists what the script does to a player.
const command = n => {
  window.commands = [];
  for (const name of ['play','pause']) n[name] = () => { commands.push(name); return HTMLMediaElement.prototype[name].call(n); };
  const place = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'currentTime');
  Object.defineProperty(n, 'currentTime', { get: () => place.get.call(n), set: at => { commands.push(at); place.set.call(n, at); } });
};
const played = `component App:
  state heard = ""
  state source = "/sound.wav"
  action length(duration: number):
    heard = \`\${heard}durationchange \${duration};\`
  action time(currentTime: number):
    heard = \`\${heard}timeupdate \${currentTime};\`
  action failed(message: string):
    heard = \`\${heard}error \${message};\`
  action replace:
    source = "/none.wav"
  action restore:
    source = "/sound.wav"
  action stale:
    heard = \`\${heard}stale;\`
  view:
    column:
      video src="/sound.wav" autoplay=true muted=true durationchange=length timeupdate=time
      video src="/none.wav" preload="auto" error=failed
      audio src=source preload="none" loadedmetadata=replace canplay=stale testId="replaced"
      button "Restore" press=restore testId="restore"
      text heard testId="heard"
`;
// Half a second of silence.
const header = 'UklGRsQPAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YaAPAAA=';
const sound = Buffer.concat([Buffer.from(header, 'base64'), Buffer.alloc(4000, 128)]);
// WebKit probes the first two bytes before requesting the rest of the recording.
const play = route => {
  const range = /^bytes=(\d+)-(\d*)$/.exec(route.request().headers().range);
  if (!range) return route.fulfill({contentType:'audio/wav', body:sound});
  const from = Number(range[1]), end = sound.length - 1;
  const last = range[2] ? Math.min(Number(range[2]), end) : end;
  const headers = {'accept-ranges':'bytes','content-range':`bytes ${from}-${last}/${sound.length}`};
  return route.fulfill({status:206, contentType:'audio/wav', headers, body:sound.subarray(from,last+1)});
};
const report = () => {
  window.reported = [];
  window.events = [];
  for (const type of ['load','error','durationchange','timeupdate','ended']) document.addEventListener(type, event => {
    const {isTrusted,target:n} = event;
    if (!isTrusted || !n.matches('img,video,audio')) return;
    reported.push([n.localName, type, type === 'timeupdate' ? n.currentTime : n.duration]);
    events.push(new WeakRef(event));
  }, true);
};
const has = event => reported.some(([name,type]) => name + ' ' + type === event);

const gestures = ['edit-submit-edit','restored-submit','restored-submit-clear','restored-clear','dialog-controls'];
for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  for (const doc of ['request','split']) for (const act of gestures) {
    test([engine,mode,doc,act].join('/'),async()=>{
      let source=contract({field:'submit',next:act.endsWith('clear')?'clear':'press',transition:'keep'},doc);
      if (act==='dialog-controls') {
        const start=source.indexOf('      input value=draft');
        source=source.slice(0,start)+'      button "Open" commandfor="box" command="show-modal" testId="open"\n'+
          '      dialog id="box" aria-label="Editor"\n'+source.slice(start).trimEnd().replace(/^/gm,'  ')+'\n';
      }
      const origin=site(publication(act,doc,mode,source),'script');
      const browser=await observedBrowser(engine), page=await browser.newPage();
      const field=page.getByTestId('field'), press=page.getByTestId('press');
      try {
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        if (act==='dialog-controls') {
          await page.getByTestId('open').click();
          expect(await page.locator('dialog').evaluate(n=>n.open)).toBe(true);
          await press.click();
        }
        if (act.startsWith('restored')) {
          await field.focus();
          await field.evaluate(n=>{n.value='k';});
        } else await field.fill('k');
        if (act==='restored-clear') await press.click();
        else await field.press('Enter');
        if (act==='restored-submit-clear') await press.click();
        if (act==='edit-submit-edit') await page.keyboard.insertText('a');
        origin.release();
        await page.waitForLoadState();
        const read=id=>page.getByTestId(id).textContent();
        const ordinary=act==='restored-clear'||act==='restored-submit-clear';
        const expected=ordinary
          ? act==='restored-clear'?['','0/0','k','k',1]:['','1/0','','',2]
          : ['k',{'edit-submit-edit':'0/1','restored-submit':'0/1','dialog-controls':'1/1'}[act],
            act==='edit-submit-edit'?'ka':'k',act==='edit-submit-edit'?'ka':'k',1];
        expect([await read('submitted'),await read('counts'),await read('model'),await field.inputValue(),
          origin.counts().scripts]).toEqual(expected);
      } finally { await browser.close().finally(origin.close); }
    },15000);
  }

  test([engine,mode,'recreated button markup'].join('/'),async()=>{
    const source=contract({field:'none',next:'press',transition:'keep'},'request')
      .replace('state editing = false','state editing = true')
      .replace('  action press:','  action toggle:\n    editing = !editing\n  action press:')
      .replace('      button "Press"', '      button "Toggle" press=toggle testId="toggle"\n      if editing:\n        button "Press"');
    const origin=site(publication('button','recreated',mode,source));
    const browser=await observedBrowser(engine), page=await browser.newPage();
    try {
      await page.goto(origin.url);
      const press=page.getByTestId('press'), toggle=page.getByTestId('toggle');
      const markup=()=>press.evaluate(n=>[n.innerHTML,...n.getAttributeNames().sort().map(k=>[k,n.getAttribute(k)])]);
      const cold=await markup();
      await toggle.click();
      expect(await press.count()).toBe(0);
      await toggle.click();
      expect(await markup()).toEqual(cold);
    } finally {await browser.close().finally(origin.close);}
  },15000);

  // The initial patch adopts both pages. The larger built page also waits for input to start.
  for (const [doc, rows] of [['request',60], ['build',240]]) {
    test([engine,mode,doc,'press before many rows'].join('/'),async()=>{
      const source=contract({field:'none',next:'press',transition:'keep',single:doc==='build'},doc)+
        '      text "Row"\n'.repeat(rows);
      const origin=site(publication('rows',doc,mode,source),'script');
      const browser=await observedBrowser(engine), page=await browser.newPage();
      try {
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        await page.getByTestId('press').click();
        origin.release();
        await page.waitForLoadState();
        expect(await page.getByTestId('counts').textContent()).toBe('1/0');
      } finally {await browser.close().finally(origin.close);}
    },15000);
  }

  for(const kind of ['check','choice'])test([engine,mode,'choice between presses',kind].join('/'),async()=>{
    const source=contract({field:'enabled',next:kind,transition:'keep'},'request').replace('    editing = true',
      '    editing = true\n    submitted = submitted + '+(kind==='check'?'`${checked}`':'choice'));
    const origin=site(publication(kind,'presses',mode,source),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage(),control=page.getByTestId('discrete');
    try{
      await page.goto(origin.url,{waitUntil:'commit'});await origin.requested;
      await page.getByTestId('press').click();
      if(kind==='check')await control.check();else await control.press('s');
      await page.getByTestId('press').click();
      origin.release();await page.waitForLoadState();
      expect([await page.getByTestId('submitted').textContent(),await page.getByTestId('choices').textContent()])
        .toEqual(kind==='check'?['falsetrue','true/a']:['ab','false/b']);
    }finally{await browser.close().finally(origin.close);}
  },15000);

  for (const kind of ['choice','check']) for (const act of ['load','press','change after press','held image','image deadline']) test([engine,mode,'shipping Back',kind,act].join('/'),async()=>{
    const press=act==='press'||act==='change after press', image=act==='held image'||act==='image deadline';
    // Keep activation inline so the server holds the session script, even in development.
    let source=contract({field:'none',next:kind,transition:'keep',single:true},'request');
    source=source.replace('    editing = true', '    editing = true\n    submitted = '+(kind==='check'?'`${checked}`':'choice')).replace('component App','source read(id: number) as shape number[]\n  url "https://rows.example/list/{id}"\ncomponent App')
      .replace('  state started','  resource rows = read(0) as shape number[] else empty()\n  state started')+
      '      text `${rows.length}` testId="loaded"\n'+'      text "."\n'.repeat(1200);
    const origin=site(publication(kind,'back',mode,source),press?'back-loaded':image?'back-image':'back-stream');
    const browser=await observedBrowser(engine,engine==='firefox'?{firefoxUserPrefs:{
      'browser.sessionhistory.max_total_viewers':0,'fission.bfcacheInParent':false}}:{});
    const page=await browser.newPage(), control=page.getByTestId('discrete');
    try {
      await page.addInitScript(({supply,image})=>{
        const current=()=>{
          const n=document.querySelector('[data-testid=discrete]');
          return n?.type==='checkbox'?n.checked:n?.value;
        };
        window.phases={};
        if(!image)window.onScriptArrival=()=>{
          window.earlyAdoption=new Promise(done=>setTimeout(()=>{
            done(!!document.querySelector('[data-testid=discrete]')._control);
          },30));
        };
        if(image){
          window.choiceWrites=[];
          for(const [proto,key] of [[HTMLInputElement.prototype,'checked'],[HTMLSelectElement.prototype,'selectedIndex']]){
            const prop=Object.getOwnPropertyDescriptor(proto,key);
            Object.defineProperty(proto,key,{...prop,set(value){
              if(this.dataset.testid==='discrete')choiceWrites.push([current(),value]);
              prop.set.call(this,value);
            }});
          }
          addEventListener('load',()=>{phases.load=current();});
          document.addEventListener('readystatechange',()=>{
            if(document.readyState==='interactive')phases.interactive=current();
          });
          addEventListener('DOMContentLoaded',()=>{
            phases.dom=current();
            setTimeout(()=>{
              phases.task=current();
              setTimeout(()=>{phases.nextTask=current();});
            });
          });
        }
        addEventListener('pageshow',e=>{
        if(performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;
        const n=document.querySelector('[data-testid=discrete]');
        if(image)phases.show=current();
        if(supply){
          if(n.type==='checkbox')n.checked=sessionStorage.choice==='true';
          else n.value=sessionStorage.choice;
        }
        window.recreated=!e.persisted;
      });},{supply:engine==='firefox'&&!image,image});
      await page.goto(origin.url);
      if(kind==='check')await control.check();else await control.selectOption('b');
      await control.evaluate(n=>sessionStorage.choice=n.type==='checkbox'?n.checked:n.value);
      await page.goto(origin.url+'outside');
      await page.goBack({waitUntil:'commit'});
      await origin.requested;
      let adoptedBeforeRestore=false;
      if(image){
        await origin.imageRequested;
        const queued=act==='held image';
        const shown=()=>control.evaluate(n=>n.type==='checkbox'?n.checked:n.value);
        let atPress;
        if(queued){atPress=await shown();await page.getByTestId('press').click();}
        origin.release();
        if(queued)origin.finish();
        await page.waitForFunction(()=>window.scriptArrived,null,{timeout:3500});
        // On the deadline row both end-of-document and the image stay on the wire.
        const delivered=await page.waitForFunction(()=>document.querySelector('[data-testid=discrete]')._control===1,null,{timeout:1000}).then(()=>true,()=>false);
        if(!queued){atPress=await shown();await page.getByTestId('press').click();}
        const held=await page.evaluate(()=>[document.readyState,document.querySelector('[data-testid=submitted]').textContent,
          document.querySelector('[data-testid=choices]').textContent]);
        const writesWhileHeld=await page.evaluate(()=>choiceWrites);
        origin.finish();
        await page.waitForFunction(()=>window.phases.nextTask!==undefined);
        const nativeWhileHeld=await control.evaluate(n=>n.type==='checkbox'?n.checked:n.value);
        origin.releaseImage();await page.waitForLoadState();
        const restored=engine==='chromium',cold=kind==='check'?false:'a',value=restored?(kind==='check'?true:'b'):cold;
        const settled=restored?(kind==='check'?'true/a':'false/b'):'false/a';
        expect({delivered,held,settled:await page.getByTestId('choices').textContent(),phases:await page.evaluate(()=>window.phases),
          nativeWhileHeld,recreated:await page.evaluate(()=>window.recreated)})
          .toEqual({delivered:true,held:[queued?'interactive':'loading',String(atPress),queued?settled:'false/a'],
            settled,phases:{interactive:cold,dom:cold,task:cold,nextTask:value,load:value,show:value},nativeWhileHeld:value,recreated:true});
        expect([undefined,queued?value:cold]).toContain(writesWhileHeld[0]?.[0]);
        if(!queued)expect(writesWhileHeld).toEqual([]);
        return;
      }
      if(press){
        await page.waitForLoadState();
        expect(await control.evaluate(n=>n.type==='checkbox'?n.checked:n.value)).toBe(kind==='check'?true:'b');
        await page.getByTestId('press').click();
        if(act==='change after press'){
          if(kind==='check')await control.uncheck();else await control.press('f');
        }
        await activateLoaded(page);
      }else{
        origin.release();
        // Let the shipping startup task run while the parser still awaits the document's end.
        await page.waitForFunction(()=>window.scriptArrived,null,{timeout:3500});
        adoptedBeforeRestore=await page.evaluate(()=>window.earlyAdoption);
        origin.finish();
        await page.waitForLoadState();
      }
      await page.waitForFunction(()=>document.querySelector('[data-testid=discrete]')._control===1);
      expect(await page.evaluate(()=>window.recreated)).toBe(true);
      expect([adoptedBeforeRestore,await page.getByTestId('choices').textContent(),await page.getByTestId('submitted').textContent()])
        .toEqual([false,act==='change after press'?'false/a':kind==='check'?'true/a':'false/b',press?(kind==='check'?'true':'b'):'']);
    } finally {await browser.close().finally(origin.close);}
  },15000);

  for (const editor of ['single','shared']) for (const order of ['input-end','end-beforeinput-input','abandoned','unmarked-input']) {
    test([engine,mode,editor,order].join('/'),async()=>{
      const source=contract({field:'enabled',next:'press',transition:'keep'},'request')+
        (editor==='shared'?'      input type="checkbox" checked=checked change=check aria-label="Check"\n':'');
      const origin=site(publication(editor,'composition',mode,source));
      const browser=await observedBrowser(engine), page=await browser.newPage(), field=page.getByTestId('field');
      try {
        await page.goto(origin.url);
        await field.evaluate((n,order)=>{
          n.focus();
          const composition=type=>n.dispatchEvent(new CompositionEvent(type,{bubbles:true}));
          const input=(type,isComposing)=>n.dispatchEvent(new InputEvent(type,{bubbles:true,isComposing}));
          composition('compositionstart');
          n.value='k';
          if(order==='end-beforeinput-input') {
            composition('compositionend');input('beforeinput',false);input('input',false);
          } else {
            input('input',true);
            if(order==='input-end')composition('compositionend');
            if(order==='abandoned')n.blur();
            if(order==='unmarked-input')input('input',false);
          }
        },order);
        await page.getByTestId('press').click();
        expect([await page.getByTestId('counts').textContent(),await field.inputValue()]).toEqual(['1/0','k']);
      } finally {await browser.close().finally(origin.close);}
    },15000);
  }

  for (const [doc,source,before,after,expected] of [
    ['press',pressed,press,null,'photo press error'],
    ['split',share(pressed),press,null,'photo press error'],
    ['split fields',share(closed),click,write,'true k k'],
    ['split checks',share(locked),checks('First'),checks('Second'),'true true'],
    ['split submit',share(sent),press,type('k','Enter'),'photo ;press;error ;send k;'],
    // The press is lost with the first fetch of the modules.
    ...mode==='release'?[['split retry',share(sent),async page=>{await press(page);await type('k')(page);},
      async (page,fail)=>{await fail();await click(page);},'photo ;error k;press;']]:[],
    ...mode==='release'?[['split filled',share(filled),press,null,'photo ;press image;error image;']]:[],
    ...mode==='release'?[
      ['split deferred',deferred,null,null,'error'],
      ['split icon',icon,page=>page.locator('path').click(),type('k'),'press;error;'],
    ]:[],
    ['split source',share(taken),click,type('k'),'press;error;'],
    ['split unchanged source',share(taken),click,null,'press;error;'],
    ['edit',edited,type('a'),type('b'),'a;'],
    ['split edit',share(edited),type('a'),type('b'),'a;'],
    ['late restoration',edited+'      text draft testId="saved"\n',type('a'),
      page=>page.getByTestId('draft').evaluate(n=>{n.blur();n.value='ab';}),'a;'],
    ['restored',edited,restore,type('b'),'a;'],
    ['locked',locked,null,checks('First','Second'),'true true'],
    ['beside',beside,null,checks('First','Second'),'true true'],
  ]) test([engine,mode,doc,'image events keep their place'].join('/'),async()=>{
    // Only a release shares modules between documents.
    const split=doc.startsWith('split')&&mode==='release';
    const origin=site(publication('image',doc,mode,source),split?null:'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    const image=Promise.withResolvers();
    let modules=Promise.withResolvers(),requested=false;
    try {
      await page.addInitScript(report);
      if(doc==='split unchanged source')await page.addInitScript(()=>{
        window.watching=new Set();
        window.targets=[];
        window.MutationObserver=class extends MutationObserver {
          observe(n,options){
            if(options.attributeFilter?.includes('src'))watching.add(this);
            super.observe(n,options);
          }
          disconnect(){watching.delete(this);super.disconnect();}
        };
        document.addEventListener('error',e=>{
          if(!e.isTrusted)targets.push(e.target===e.composedPath()[0]);
        },true);
      });
      if(doc==='split deferred')await page.route('**/lines/*',route=>route.fulfill({json:['arrived'],headers:{'access-control-allow-origin':'*'}}));
      await page.route('**/late.svg',route=>image.promise.then(()=>route.abort()));
      await page.route('**/regions/*',route=>{requested=true;return modules.promise.then(()=>route.continue(),()=>route.abort());});
      await page.goto(origin.url,{waitUntil:'commit'});
      await before?.(page);
      image.resolve();
      await page.waitForFunction(has,'img error');
      await after?.(page,async()=>{
        // Firefox prints a handle for the error. Wait for the boot to report the failed import.
        const said=page.waitForEvent('console',message=>message.type()==='error'&&
          message.args()[0]?.evaluate(error=>error instanceof TypeError&&error.message.includes('/regions/')));
        modules.reject();
        await said;
        modules=Promise.withResolvers();
      });
      origin.release();modules.resolve();
      const heard=page.getByTestId('heard');
      if(doc==='split deferred')await page.getByText('arrived',{exact:true}).waitFor();
      else if(doc==='split icon')await page.waitForFunction(()=>document.querySelector('img')._eventAttached);
      else await heard.filter({hasText:/./}).waitFor();
      if(doc==='late restoration')expect([await page.getByTestId('draft').inputValue(),await page.getByTestId('saved').textContent()]).toEqual(['ab','ab']);
      if(doc==='split icon')expect(await page.getByTestId('draft').inputValue()).toBe('k');
      expect(await heard.textContent()).toBe(expected);
      expect(requested).toBe(split);
      if(doc==='split unchanged source')expect(await page.evaluate(()=>[watching.size,targets])).toEqual([0,[true]]);
      if(engine==='chromium'){
        // The page keeps no event that it has delivered.
        const session=await page.context().newCDPSession(page);
        await session.send('HeapProfiler.collectGarbage');
        expect(await page.evaluate(()=>events.filter(event=>event.deref()).length)).toBe(0);
      }
    } finally {image.resolve();modules.resolve();origin.close();await browser.close();}
  },15000);

  // A browser blocks the `autoplay` of a video with sound.
  for (const start of ['muted','autoplay']) for (const paused of ['paused','true']) for (const away of [false,true]) test([engine,mode,'an early play',start,'paused='+paused,away?'stops off the screen':'goes on'].join('/'),async()=>{
    const origin=site(publication('media',['player',start,paused].join('-'),mode,player.replace('muted',start).replace('paused=paused','paused='+paused)),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav',play);
      // The browser takes an evaluation for an act of a person, and lets `autoplay` start after one.
      await page.addInitScript(()=>document.addEventListener('canplaythrough',()=>console.log('blocked'),{capture:true,once:true}));
      const blocked=start==='muted'||page.waitForEvent('console',message=>message.text()==='blocked');
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      await blocked;
      const video=page.getByTestId('player'),heard=page.getByTestId('heard');
      // Someone who starts a player points at it. `play` is reported before the promise settles.
      await video.hover();
      await video.evaluate(n=>n.play());
      if(away)await page.evaluate(()=>scrollTo(0,2000));
      origin.release();
      await heard.filter({hasText:'play;'}).waitFor();
      if(!away){
        // A command of the first turn would report before the next time does.
        await video.evaluate(n=>new Promise(done=>n.addEventListener('timeupdate',done,{once:true})));
        expect([await heard.textContent(),await video.evaluate(n=>n.paused)]).toEqual(['play;',false]);
        await page.evaluate(()=>scrollTo(0,2000));
      }
      await heard.filter({hasText:'pause;'}).waitFor();
      expect([await heard.textContent(),await video.evaluate(n=>n.paused)]).toEqual(['play;pause;',true]);
    } finally {origin.close();await browser.close();}
  },15000);

  // The page's own `paused` undoes a start by `autoplay`, and no action hears of it. A press
  // also stops a start that waits for its sound.
  for (const [app,act,says,stops] of [
    ['both','nothing','',true],
    ['covered','nothing','',true],
    ['both','a click beside it','',true],
    ['typing','typing beside it','',true],
    ['both','Play','play;',false],
    ['both','Play first','play;',false],
    ['both','Play twice','',true],
    ['sources','Play','play;',false],
    ['starts','nothing','',true],
    ['starts','Play','play;',false],
    ['touched','Play first','play;',true],
  ]) test([engine,mode,'the page stops an early start','hears '+app,act].join('/'),async()=>{
    const origin=site(publication('media','automatic-'+app,mode,automatics[app]),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage(),loaded=Promise.withResolvers();
    try {
      await page.route('**/sound.wav*',async route=>{await loaded.promise;await play(route);});
      // The browser takes an evaluation for an act of a person.
      await page.addInitScript(()=>{for(const type of ['playing','pause'])document.addEventListener(type,()=>console.log(type),true);});
      const said=type=>page.waitForEvent('console',message=>message.text()===type);
      const plays=said('playing');
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const video=page.getByTestId('player'),heard=page.getByTestId('heard');
      if(act==='a click beside it'){
        const {x,y,height}=await video.boundingBox();
        await page.mouse.click(x+8,y+height+200);
      }
      if(app==='typing'){
        await page.getByTestId('draft').focus();
        await video.hover();
        await page.keyboard.press('a');
      }
      if(app==='touched')await video.evaluate(n=>{n.play();});
      if(act==='Play first')await click(page);
      loaded.resolve();
      await plays;
      if(app==='sources')for(let turns=0;turns<2;turns++)await page.getByTestId('next').click();
      for(let presses=act==='Play twice'?2:act==='Play'?1:0;presses;presses--)await click(page);
      // Another source drops the report of the stop.
      const paused=app==='sources'||app==='typing'||said('pause');
      origin.release();
      await paused;
      if(app==='typing')await page.waitForLoadState();
      if(!stops){
        await heard.filter({hasText:'play;'}).waitFor();
        // Another command would report before the next time does.
        await video.evaluate(n=>new Promise(done=>n.addEventListener('timeupdate',done,{once:true})));
      }
      expect([await heard.textContent(),await video.evaluate(n=>n.paused)]).toEqual([says,stops]);
      if(!stops&&app!=='starts'){
        await video.evaluate(n=>n.pause());
        await heard.filter({hasText:'play;pause;'}).waitFor();
      }
    } finally {loaded.resolve();origin.close();await browser.close();}
  },15000);

  // Someone starts the player just before the script, whose first command then comes before the event.
  for (const [app,source,says] of [['both',automatics.both,'play;'],['starts',automatics.starts,'play;'],['chosen',chosen,'plays']])
    test([engine,mode,'a start that the script has yet to hear of',app].join('/'),async()=>{
      const origin=site(publication('media',app==='chosen'?app:'automatic-'+app,mode,source),'script',html=>{
        const {bodyStart}=activationScript(html);
        return html.slice(0,bodyStart)+"document.querySelector('[data-testid=player]').play();"+html.slice(bodyStart);
      });
      const browser=await observedBrowser(engine),page=await browser.newPage(),loaded=Promise.withResolvers();
      try {
        // `autoplay` waits for the sound.
        await page.route('**/sound.wav',async route=>{await loaded.promise;await play(route);});
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        const video=page.getByTestId('player'),heard=page.getByTestId('heard');
        await video.click();
        origin.release();
        await heard.filter({hasText:says}).waitFor();
        loaded.resolve();
        await video.evaluate(n=>new Promise(done=>n.addEventListener('timeupdate',done,{once:true})));
        expect([await heard.textContent(),await video.evaluate(n=>n.paused)]).toEqual([says,false]);
      } finally {loaded.resolve();origin.close();await browser.close();}
    },15000);

  for (const [doc,source] of [['stored',stored],['stored-alone',stored.replace('      if extra:\n        text "Extra"\n','')]])
    test([engine,mode,'a stored source plays, whatever someone did before',doc].join('/'),async()=>{
      const origin=site(publication('media',doc,mode,source),'back');
      const browser=await observedBrowser(engine),page=await browser.newPage();
      try {
        await page.route('**/sound.wav*',play);
        await page.goto(origin.url);
        await page.getByTestId('next').click();
        await page.waitForFunction(()=>localStorage.length===2);
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        const video=page.getByTestId('player'),heard=page.getByTestId('heard');
        await video.evaluate(n=>n.play());
        origin.release();
        await heard.filter({hasText:'play;'}).waitFor();
        expect([await heard.textContent(),await video.evaluate(n=>[n.paused,new URL(n.src).search])]).toEqual(['play;',[false,'?2']]);
      } finally {origin.close();await browser.close();}
    },15000);

  test([engine,mode,'a player that someone stopped or moved stays there'].join('/'),async()=>{
    const origin=site(publication('media','stopped',mode,stopped),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav*',play);
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const video=page.getByTestId('player'),heard=page.getByTestId('heard');
      await video.evaluate(async n=>{
        await n.play();
        while(!n.currentTime)await new Promise(done=>n.addEventListener('timeupdate',done,{once:true}));
        await new Promise(done=>{n.addEventListener('pause',done,{once:true});n.pause();});
      });
      const [sought,switched]=['sought','switched'].map(id=>page.getByTestId(id));
      for(const player of [sought,switched])await player.evaluate(async n=>{
        if(!n.readyState)await new Promise(done=>n.addEventListener('loadedmetadata',done,{once:true}));
        await new Promise(done=>{n.addEventListener('seeked',done,{once:true});n.currentTime=.3;});
      });
      for(const player of [video,sought])await player.evaluate(command);
      origin.release();
      await heard.filter({hasText:'pause;'}).waitFor();
      expect(await heard.textContent()).toBe('play;pause;');
      expect(await page.evaluate(()=>commands)).toEqual([]);
      expect(await sought.evaluate(n=>n.currentTime)).toBe(.3);
      // A source that an action takes goes on from there.
      await page.waitForFunction(()=>{const n=document.querySelector('[data-testid=switched]');return n.currentSrc.endsWith('?2')&&n.currentTime===.3;});
    } finally {origin.close();await browser.close();}
  },15000);

  test([engine,mode,'a press moves a player back to a place that it had left'].join('/'),async()=>{
    const origin=site(publication('media','jumps',mode,jumps),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav',play);
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const video=page.getByTestId('player');
      await page.getByTestId('middle').click();
      await video.evaluate(async n=>{
        const ended=new Promise(done=>n.addEventListener('ended',done,{once:true}));
        await n.play();
        await ended;
      });
      await page.getByTestId('end').click();
      origin.release();
      await page.waitForLoadState();
      const position=await video.evaluate(async n=>{
        if(n.seeking)await new Promise(done=>n.addEventListener('seeked',done,{once:true}));
        return n.currentTime;
      });
      expect([position,await page.getByTestId('place').textContent()]).toEqual([.5,'0.5']);
    } finally {origin.close();await browser.close();}
  },15000);

  for(const seek of ['settled','pending'])test([engine,mode,'a metadata action keeps a later pause and seek',seek].join('/'),async()=>{
    const origin=site(publication('media','metadata',mode,onMetadata),'script',html=>{
      if(seek==='settled')return html;
      // Seek in the activation task, before the browser can deliver the seeking event.
      const {bodyStart}=activationScript(html);
      return html.slice(0,bodyStart)+"document.querySelector('video').currentTime=.1;"+html.slice(bodyStart);
    });
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav',play);
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const video=page.getByTestId('player');
      await video.evaluate(async (n,pending)=>{
        await n.play();
        await new Promise(done=>{n.addEventListener('pause',done,{once:true});n.pause();});
        if(!pending)await new Promise(done=>{n.addEventListener('seeked',done,{once:true});n.currentTime=.1;});
      },seek==='pending');
      origin.release();
      await page.getByTestId('heard').filter({hasText:'ready'}).waitFor();
      await page.waitForFunction(()=>!document.querySelector('video').seeking);
      expect(await video.evaluate(n=>[n.paused,n.currentTime])).toEqual([true,.1]);
    } finally {origin.close();await browser.close();}
  },15000);

  test([engine,mode,'a player keeps what someone chose after a press'].join('/'),async()=>{
    const origin=site(publication('media','chosen',mode,chosen),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav',play);
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const video=page.getByTestId('player');
      await video.evaluate(n=>n.play());
      await click(page);
      for(let covers=0;covers<2;covers++)await page.getByTestId('cover').click();
      await video.evaluate(async n=>{
        await new Promise(done=>{n.addEventListener('pause',done,{once:true});n.pause();});
        await new Promise(done=>{n.addEventListener('timeupdate',done,{once:true});n.currentTime=.1;});
        await n.play();
      });
      await video.evaluate(command);
      origin.release();
      await page.getByTestId('heard').filter({hasText:'plays'}).waitFor();
      expect([await page.evaluate(()=>commands),await video.evaluate(n=>n.paused)]).toEqual([[],false]);
    } finally {origin.close();await browser.close();}
  },15000);

  // A person can start the player before or after the press that covers it.
  for(const first of ['play','cover'])test([engine,mode,'a press stops a player that is covered for a while',first].join('/'),async()=>{
    const origin=site(publication('media','chosen',mode,chosen),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav',play);
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const video=page.getByTestId('player'),cover=page.getByTestId('cover');
      const steps={play:()=>video.evaluate(n=>n.play()),cover:()=>cover.click()};
      await steps[first]();
      await steps[first==='play'?'cover':'play']();
      await click(page);
      await cover.click();
      await video.evaluate(n=>{window.stops=new Promise(done=>n.addEventListener('pause',done,{once:true}));});
      origin.release();
      await page.evaluate(()=>stops);
      expect(await page.getByTestId('heard').textContent()).toBe('stopped');
    } finally {origin.close();await browser.close();}
  },15000);

  test([engine,mode,'a command reaches each player, whatever someone did before'].join('/'),async()=>{
    const origin=site(publication('media','several',mode,several),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.route('**/sound.wav*',play);
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const [heard,silent,sought,automatic]=['heard','silent','sought','automatic'].map(id=>page.getByTestId(id));
      await automatic.evaluate(n=>n.paused&&new Promise(done=>n.addEventListener('playing',done,{once:true})));
      await page.getByTestId('next').click();
      await click(page);
      for(const player of [heard,silent])await player.evaluate(n=>n.play());
      await sought.evaluate(async n=>{
        if(!n.readyState)await new Promise(done=>n.addEventListener('loadedmetadata',done,{once:true}));
        await new Promise(done=>{n.addEventListener('seeked',done,{once:true});n.currentTime=.1;});
      });
      origin.release();
      const reaches=(player,state)=>player.evaluate(async(n,state)=>{
        while(!n.currentSrc.endsWith('?2')||(state==='plays'?n.paused||!n.currentTime:n.currentTime!==.3))await new Promise(done=>n.addEventListener('timeupdate',done,{once:true}));
      },state);
      for(const player of [heard,silent])await reaches(player,'plays');
      await reaches(sought,'moved');
      // The page keeps this one paused, and no one started it.
      expect(await automatic.evaluate(n=>n.paused)).toBe(true);
    } finally {origin.close();await browser.close();}
  },15000);

  test([engine,mode,'media events keep their values'].join('/'),async()=>{
    const origin=site(publication('media','values',mode,played),'script');
    const browser=await observedBrowser(engine),page=await browser.newPage();
    try {
      await page.addInitScript(report);
      await page.route('**/*.wav',route=>route.request().url().endsWith('/sound.wav')?play(route):route.abort());
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      for(const event of ['video ended','video error'])await page.waitForFunction(has,event);
      // The second event is of the load that the first one ends, although the press restores its source.
      const audio=page.getByTestId('replaced');
      await audio.dispatchEvent('loadedmetadata');
      await page.getByTestId('restore').click();
      await audio.dispatchEvent('canplay');
      const sent=await page.evaluate(()=>reported.filter(([,type])=>type!=='ended'));
      origin.release();
      await page.waitForLoadState();
      const heard=(await page.getByTestId('heard').textContent()).split(';').slice(0,-1).map(event=>event.split(' '));
      expect(heard.map(([type])=>type)).toEqual(sent.map(([,type])=>type));
      expect(sent.filter(([,type])=>type==='timeupdate').length).toBeGreaterThan(1);
      for(const [i,[type,value]] of heard.entries())if(type!=='error')expect(Number(value),type).toBeCloseTo(sent[i][2],1);
    } finally {origin.close();await browser.close();}
  },15000);
}
