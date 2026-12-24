import {afterAll, expect, test} from 'bun:test';
import {readFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {observedBrowser} from './observed-browser.mjs';
import {contract} from './shapes.mjs';
import {activateLoaded, publications, site} from './sites.mjs';

const base=contract({field:'enabled',next:'press',transition:'keep'},'request')
  .replace('button "Press"', 'button "Press" retainFocus=true')
  .replace('    editing = true','    submitted = draft\n    editing = true');
const submit=base.replace('input value=draft input=edit','input value=draft input=edit submit=send');
const signIn = `  state count = 0
  action signIn:
    count = count + 1
`;
const fields = `      input autocomplete="username" aria-label="Name"
      input type="password" autocomplete="current-password" submit=signIn aria-label="Password"
      text count.toString() testId="count"
`;
const routedLogin = `component App:
${signIn}  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
`;
// Enough conditional rows to split the route or share a deferred script across documents.
const rows = n => Array.from({length:n}, (_, i) =>
  '      if count == 0:\n        text `Item ' + i + ' quantity remaining is ${count}`\n').join('');
// The first document supplies the session. With eight request shells the
// publisher can project later documents using just their own route.
const requestShells = Array.from({length:8}, (_, i) =>
  `  item${i} "/item${i}/:id" render=request\n`).join('');
const splitLogin = request => `routes nav:
  about "/about" render=${request ? 'request' : 'build'}
  start "/" render=build
  home "/home" render=build
${request ? requestShells : ''}  notfound render=build
${routedLogin}      if top(nav).name == "start":
        link "Open" href="/home"
        button "Add" press=signIn
        text count.toString()
      elif top(nav).name == "home":
${(fields + rows(request ? 0 : 60)).replace(/^ +/gm, '  $&')}      else:
        text "About"
`;
const deferredLogin = `routes nav:
  start "/" render=build
  a "/a" render=build
  b "/b" render=build
  c "/c" render=build
  notfound render=build
${routedLogin}      link "Open" href="/a"
${fields}${rows(300)}`;
const sharedLogin = `component App:
${signIn}  view:
    column:
      Login(label="First", submitAction=signIn)
      Login(label="Second", submitAction=signIn)
      text count.toString() testId="count"
${rows(160)}component Login(label: string, submitAction: action()):
  view:
    column:
      input autocomplete="username" aria-label=label
      input type="password" autocomplete="current-password" submit=submitAction aria-label="Password"
`;
const login = `component Login:
  state email = ""
  state password = ""
  state trace = ""
  action setEmail(s: string):
    email = s
  action setPassword(s: string):
    password = s
  action signIn:
    trace = trace + (email == "user@example.invalid" && password == "sample" ? "S" : "?")
  view:
    column:
      input type="email" autocomplete="username" value=email input=setEmail aria-label="E-mail"
      input type="password" autocomplete="current-password" value=password input=setPassword submit=signIn aria-label="Password"
      button "Sign in" press=signIn
      text trace testId="trace"
`;
const docs=publications({
  login, deferredLogin, sharedLogin,
  changeLogin: login.replace('input=setEmail', 'change=setEmail'),
  splitLogin: splitLogin(false),
  requestLogin: splitLogin(true),
  labeledLogin: `component App:
${signIn}  action next:
    count = count + 10
  view:
    column:
      column gap=6:
        text "E-mail"
        input type="email" autocomplete="email" submit=next aria-label="E-mail"
      Password(enter=signIn)
      text count.toString() testId="count"
component Password(enter: action()):
  view:
    column gap=6:
      text "Password"
      input type="password" autocomplete="current-password" submit=enter aria-label="Password"
`,
  repeatedLogin: `component App:
${signIn}  view:
    column:
      for group in [1, 1, 2] key=group:
        column:
          for row in [1] key=row:
            input autocomplete="section-a username webauthn" aria-label="Name"
            input type="password" autocomplete="section-a current-password" submit=signIn aria-label="Password"
      input autocomplete="username" aria-label="New name"
      input type="password" autocomplete="new-password" submit=signIn aria-label="New password"
      text count.toString() testId="count"
`,
  submit,
  edits:base,
  independent:base.replace('  state presses', '  state other = "b"\n  state presses')
    .replace('    submitted = draft\n    editing', '    submitted = draft + other\n    editing')
    .replace('  action edit(', '  action another(value: string)\n    other = value\n  action edit(')+
    '      input value=other input=another aria-label="Second" testId="second"\n      text other testId="other"\n',
  pair:submit+'      input value=draft input=edit aria-label="Second" testId="second"\n',
  caret:base.replace('state draft = "a"','state draft = "abc"').replace('    draft = ""\n',''),
  'single-cancelled':base,
  'shared-cancelled':base+'      input type="checkbox" checked=checked change=check aria-label="Check"\n',
  single:base.replace('state draft = "a"','state draft = ""'),
  shared:base.replace('state draft = "a"','state draft = ""')+
    '      input type="checkbox" checked=checked change=check aria-label="Check"\n',
});
afterAll(()=>docs.close());

for (const kind of ['splitLogin', 'requestLogin']) {
  const splitDir = docs.dirs.get(kind + '/release');
  test(`${kind} static siblings of login fields ship no script`, () => {
    expect(readFileSync(join(splitDir, 'about/index.html'), 'utf8')).not.toContain('<script');
  });

  test(`${kind} fields submit only from the password after in-page navigation`, async () => {
    const origin = site(splitDir);
    const browser = await observedBrowser(), page = await browser.newPage();
    try {
      await page.goto(origin.url);
      await page.getByText('Open').click();
      await page.getByLabel('Name').press('Enter');
      expect(origin.counts().scripts).toBe(1);
      expect(origin.counts().chunks).toBeGreaterThan(0);
      expect(await page.getByTestId('count').textContent()).toBe('0');
      await page.getByLabel('Password').press('Enter');
      expect(await page.getByTestId('count').textContent()).toBe('1');
    } finally {
      await browser.close().finally(origin.close);
    }
  });
}

test('labeled login fields share one owner and keep their own submit actions', async () => {
  const origin = site(docs.dirs.get('labeledLogin/release'));
  const browser = await observedBrowser(), page = await browser.newPage();
  try {
    await page.goto(origin.url);
    const user = page.getByLabel('E-mail');
    expect(await user.evaluate(n => !!n.form && n.form === document.querySelector('[type=password]').form)).toBe(true);
    await user.press('Enter');
    expect(await page.getByTestId('count').textContent()).toBe('10');
    await page.getByLabel('Password').press('Enter');
    expect(await page.getByTestId('count').textContent()).toBe('11');
  } finally {
    await browser.close().finally(origin.close);
  }
});

for (const split of [true, false]) {
  test(`login fields keep the original Enter target while loading a ${split ? 'route' : 'shared script'}`, async () => {
    const origin = site(docs.dirs.get(split ? 'splitLogin/release' : 'deferredLogin/release'));
    const browser = await observedBrowser(), page = await browser.newPage();
    try {
      origin.holdTemplate();
      await page.goto(origin.url + (split ? 'home' : ''), {waitUntil:'commit'});
      await page.locator(split ? 'script[type=importmap]' : 'script[defer]').waitFor({state:'attached'});
      const user = page.getByLabel('Name'), password = page.getByLabel('Password');
      await user.press('Enter');
      await password.focus();
      await origin.requested;
      await password.press('Enter');
      origin.release();
      await page.waitForLoadState();
      await page.getByTestId('count').filter({hasText:/^[1-9]/}).waitFor();
      await user.press('Enter');
      expect(await page.getByTestId('count').textContent()).toBe('1');
    } finally {
      await browser.close().finally(origin.close);
    }
  }, 15000);
}

test('shared login fields keep both form IDs through adoption', async () => {
  const origin = site(docs.dirs.get('sharedLogin/release'), 'script');
  const browser = await observedBrowser(), page = await browser.newPage();
  const ids = () => page.locator('input').evaluateAll(fields => fields.map(n => n.form?.id));
  try {
    await page.goto(origin.url, {waitUntil:'commit'});
    await origin.requested;
    await page.getByLabel('Second').waitFor();
    const [first,,second] = await ids();
    expect(first).toBeTruthy();
    expect(second).toBeTruthy();
    expect(first).not.toBe(second);
    origin.release();
    await page.waitForLoadState();
    await page.getByLabel('Password').last().press('Enter');
    expect(await ids()).toEqual([first, first, second, second]);
  } finally {
    await browser.close().finally(origin.close);
  }
});

function mountedLogin(kind, name, ...flags) {
  const app = dirname(docs.dirs.get(kind + '/release')), out = join(app, name);
  const result = Bun.spawnSync([docs.publisher, '--static-web', 'build', app, '--out', out, ...flags]);
  expect(result.exitCode, result.stdout + result.stderr).toBe(0);
  return readFileSync(join(out, flags[0] === '--embed' ? 'index.js' : 'index.html'), 'utf8');
}

async function checkLogins(page, count) {
  const users = page.getByLabel('E-mail'), passwords = page.getByLabel('Password');
  for (let i = 0; i < count; i++) {
    const user = users.nth(i), password = passwords.nth(i);
    expect(await user.evaluate(n => !!n.form && n.form === n.parentElement.querySelector('[type=password]').form)).toBe(true);
    await user.fill('user@example.invalid');
    await password.fill('sample');
    await user.press('Enter');
    expect(await page.getByTestId('trace').nth(i).textContent()).toBe('');
    await password.press('Enter');
  }
  expect(await page.getByTestId('trace').allTextContents()).toEqual(Array(count).fill('S'));
}

test('login fragments keep submit local to each light and shadow root', async () => {
  const fragment = (name, kind = 'login') => mountedLogin(kind, name, '--fragment', name);
  const browser = await observedBrowser(), page = await browser.newPage();
  try {
    await page.setContent(`<div id="left">${fragment('left')}</div><div id="right">${fragment('right')}</div>`);
    // A change-only reader puts the second panel outside ordered early input.
    for (const [id, kind] of [['early', 'login'], ['late', 'changeLogin']]) {
      await page.evaluate(([id, html]) => {
        const host = document.body.appendChild(document.createElement('div'));
        host.id = id;
        const root = host.attachShadow({mode:'open'});
        root.innerHTML = html;
        for (const script of root.querySelectorAll('script')) {
          const active = document.createElement('script');
          active.text = script.text;
          script.replaceWith(active);
        }
      }, [id, fragment(id, kind)]);
    }
    await checkLogins(page, 4);
  } finally {
    await browser.close();
  }
});

test('embedded login fields submit only within their own light or shadow root', async () => {
  const browser = await observedBrowser(), page = await browser.newPage();
  try {
    await page.evaluate(async source => {
      const {mount} = await import(URL.createObjectURL(new Blob([source], {type:'text/javascript'})));
      for (const shadow of [false, false, true]) {
        mount(document.body.appendChild(document.createElement('div')), {shadow});
      }
    }, mountedLogin('login', 'embed', '--embed'));
    await checkLogins(page, 3);
  } finally {
    await browser.close();
  }
});

async function frame(page) {
  return page.evaluate(()=>{
    const by=id=>document.querySelector('[data-testid="'+id+'"]'), field=by('field');
    return [by('submitted').textContent, by('model').textContent, field.value, by('counts').textContent];
  });
}

for (const mode of ['release','development']) {
  test(`${mode} login fields keep separate owners across repeated rows`, async () => {
    const origin = site(docs.dirs.get('repeatedLogin/' + mode), 'script');
    const browser = await observedBrowser(), page = await browser.newPage();
    const owners = () => page.locator('input').evaluateAll(fields =>
      fields.map(n => Array.from(document.forms).indexOf(n.form)));
    try {
      await page.goto(origin.url, {waitUntil:'commit'});
      await origin.requested;
      await page.getByLabel('New password').waitFor();
      expect(await owners()).toEqual([0, 0, 1, 1, 2, 2, -1, 3]);
      origin.release();
      await page.waitForLoadState();
      await page.getByLabel('Password', {exact:true}).last().press('Enter');
      expect(await page.getByTestId('count').textContent()).toBe('1');
      expect(await owners()).toEqual([0, 0, 1, 1, 2, 2, -1, 3]);
    } finally {
      await browser.close().finally(origin.close);
    }
  });

  test(`${mode} login fields share a form and only Enter in the password submits`, async () => {
    const origin = site(docs.dirs.get('login/' + mode), 'script', undefined, true);
    const browser = await observedBrowser(), page = await browser.newPage();
    const user = page.getByLabel('E-mail'), password = page.getByLabel('Password');
    const trace = page.getByTestId('trace');
    const paired = () => user.evaluate(n => !!n.form && n.form === document.querySelector('[type=password]').form);
    try {
      await page.goto(origin.url, {waitUntil:'commit'});
      await origin.requested;
      expect(await paired()).toBe(true);
      // A password manager can fill both fields silently before activation.
      await user.evaluate(n => { n.value = 'user@example.invalid'; });
      await password.evaluate(n => { n.value = 'sample'; });
      await user.press('Enter');
      await page.keyboard.press('Tab');
      expect(await password.evaluate(n => n === document.activeElement)).toBe(true);
      await page.keyboard.press('Enter');
      origin.release();
      await page.waitForLoadState();
      expect(await trace.textContent()).toBe('S');
      expect(await paired()).toBe(true);
      await user.press('Enter');
      expect(await trace.textContent()).toBe('S');
      await password.press('Enter');
      expect(await trace.textContent()).toBe('SS');
      await page.keyboard.press('Tab');
      const button = page.getByRole('button', {name:'Sign in'});
      expect(await button.evaluate(n => n === document.activeElement)).toBe(true);
      await button.click();
      expect(await trace.textContent()).toBe('SSS');
    } finally {
      await browser.close().finally(origin.close);
    }
  });

  for(const engine of ['chromium','firefox']) for(const act of ['click','submit','two fields','before click','plain object']){
    test([engine,mode,'default sample',act].join('/'),async()=>{
      const kind=act==='two fields'?'independent':act==='submit'||act==='plain object'?'submit':'edits';
      const origin=site(docs.dirs.get(kind+'/'+mode),'script');
      const browser=await observedBrowser(engine),page=await browser.newPage();
      const field=page.getByTestId('field'),press=page.getByTestId('press');
      try{
        await page.goto(origin.url,{waitUntil:'commit'});await origin.requested;
        const assign=n=>{n.value='z';};
        if(act==='plain object'){
          await press.evaluate(n=>{
            for(let root=n;root;root=root.parentElement)if(root._log){
              const object={isTrusted:true,stopPropagation(){},preventDefault(){}};
              root._log.push([n,object],[root.querySelector('[data-submit]'),object]);
              break;
            }
          });
        }else{
          if(act==='before click')await field.evaluate(assign);
          if(act==='submit')await field.press('Enter');else await press.click();
          if(act!=='before click')await field.evaluate(assign);
          if(act==='two fields')await page.getByTestId('second').evaluate(n=>{n.value='y';});
        }
        origin.release();await page.waitForLoadState();
        const expected={
          click:['a','z','z','1/0'],submit:['a','z','z','0/1'],
          'before click':['z','z','z','1/0'],'two fields':['ab','z','z','1/0'],
          'plain object':['','a','a','0/0'],
        };
        expect(await frame(page)).toEqual(expected[act]);
        if(act==='two fields')expect([await page.getByTestId('other').textContent(),await page.getByTestId('second').inputValue()]).toEqual(['y','y']);
      }finally{await browser.close().finally(origin.close);}
    },15000);
  }
  for (const engine of ['chromium','firefox']) for (const editor of ['single','shared']) for (const act of ['confirmed','open','cancelled','live-paste']) {
    test([engine,mode,editor,engine==='chromium'?'native':'direct composition',act].join('/'),async()=>{
      const early=act!=='live-paste', origin=site(docs.dirs.get((editor+(act==='cancelled'?'-cancelled':''))+'/'+mode),early?'script':undefined);
      const browser=await observedBrowser(engine),page=await browser.newPage();
      const field=page.getByTestId('field'),press=page.getByTestId('press');
      try {
        await page.goto(origin.url,{waitUntil:early?'commit':'load'});
        if(early)await origin.requested;
        await field.focus();
        const cdp=engine==='chromium'?await page.context().newCDPSession(page):null;
        const initial=await field.inputValue();
        const compose=text=>cdp?cdp.send('Input.imeSetComposition',{text,selectionStart:text.length,selectionEnd:text.length}):
          field.evaluate((n,[value,text])=>{
            if(text)n.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true}));
            n.value=value+text;
            n.dispatchEvent(new InputEvent('input',{bubbles:true,isComposing:true}));
            if(!text)n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true}));
          },[initial,text]);
        const confirm=()=>cdp?cdp.send('Input.insertText',{text:'ka'}):
          field.evaluate(n=>n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true})));
        if(act==='cancelled')await field.press('End');
        await compose('ka');
        if(act==='cancelled')await compose('');
        else if(act!=='open')await confirm();
        if(act!=='open')await press.click();
        origin.release();
        await page.waitForLoadState();
        if(act==='open'){
          expect(await frame(page)).toEqual(['','ka','ka','0/0']);
          await confirm();
          await press.click();
        }
        if(act==='live-paste'){
          await field.selectText();
          if(cdp){
            await page.context().grantPermissions(['clipboard-read','clipboard-write']);
            await page.evaluate(()=>navigator.clipboard.writeText('paste'));
            await field.press('ControlOrMeta+v');
          }else await field.evaluate(n=>{
            n.value='paste';n.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertFromPaste'}));
          });
          expect(await frame(page)).toEqual(['ka','paste','paste','1/0']);
        } else {
          expect(await frame(page)).toEqual(act==='cancelled'?['a','a','a','1/0']:['ka','ka','ka','1/0']);
          await field.selectText();
          await page.keyboard.insertText('x');
          expect(await field.inputValue()).toBe('x');
          expect(await page.getByTestId('model').textContent()).toBe('x');
        }
      } finally {await browser.close().finally(origin.close);}
    },15000);
  }
  test(['chromium',mode,'recreated text before Save'].join('/'),async()=>{
    const origin=site(docs.dirs.get('edits/'+mode),'back-loaded');
    const browser=await observedBrowser('chromium'),page=await browser.newPage();
    const field=page.getByTestId('field');
    try{
      await page.goto(origin.url);
      await field.fill('k');
      await page.goto(origin.url+'outside');
      await page.goBack();
      await origin.requested;
      expect(await field.inputValue()).toBe('k');
      await page.getByTestId('press').click();
      await field.press('End');
      await page.keyboard.insertText('x');
      await activateLoaded(page);
      expect(await frame(page)).toEqual(['k','kx','kx','1/0']);
    } finally {await browser.close().finally(origin.close);}
  },15000);
  for(const act of ['silent before other submit','untrusted edit after other field','silent edit after other field']){
    test(['chromium',mode,act].join('/'),async()=>{
      const origin=site(docs.dirs.get('pair/'+mode),'script');
      const browser=await observedBrowser('chromium'),page=await browser.newPage();
      const field=page.getByTestId('field'),second=page.getByTestId('second');
      try{
        await page.goto(origin.url,{waitUntil:'commit'});await origin.requested;
        if(act==='silent before other submit'){
          await second.evaluate(n=>{n.value='k';});
          await field.press('Enter');
          await second.press('End');
          await page.keyboard.insertText('x');
        }else{
          await field.fill('first');
          await second.fill('second');
          await field.evaluate((n,event)=>{n.value='last';if(event)n.dispatchEvent(new InputEvent('input',{bubbles:true}));},act.startsWith('untrusted'));
          await page.getByTestId('press').click();
        }
        origin.release();await page.waitForLoadState();
        expect(await page.getByTestId('submitted').textContent()).toBe('');
      }finally{await browser.close().finally(origin.close);}
    },15000);
  }
  for(const engine of ['chromium','firefox']) for(const act of ['untrusted-input','silent','caret','restored-click-edit','forged','forged-entry','silent-tail','silent after Save']){
    test([engine,mode,'before activation',act].join('/'),async()=>{
      const origin=site(docs.dirs.get((act==='caret'?'caret':act.startsWith('forged')?'submit':'edits')+'/'+mode),'script');
      const browser=await observedBrowser(engine),page=await browser.newPage();
      const field=page.getByTestId('field'),press=page.getByTestId('press');
      try{
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        await field.focus();
        if(act==='caret'){
          await field.evaluate(n=>n.setSelectionRange(1,1));
          await page.keyboard.insertText('X');
          await press.click();
          await field.evaluate(n=>n.setSelectionRange(2,2));
          await field.press('Backspace');
          await field.evaluate(n=>{
            const value=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');
            n.writes=0;
            Object.defineProperty(n,'value',{get:value.get,set(v){this.writes++;value.set.call(this,v);}});
          });
        } else if(act==='silent after Save'){
          await field.fill('saved');
          await press.click();
          await field.evaluate(n=>{n.value='later';});
        } else if(act==='silent-tail'){
          await press.click();
          await field.press('End');
          await page.keyboard.insertText('b');
          await field.evaluate(n=>{n.value='a';});
        } else if(act==='forged-entry'){
          await field.evaluate(n=>{
            const button=document.querySelector('[data-testid=press]');
            for(let r=n;r;r=r.parentElement)if(r._log){
              r._log.push([button,new MouseEvent('click')],[n,new SubmitEvent('submit')]);
              break;
            }
          });
        } else if(act==='forged'){
          await press.evaluate(n=>n.dispatchEvent(new MouseEvent('click',{bubbles:true})));
          await field.evaluate(n=>n.form.dispatchEvent(new SubmitEvent('submit',{bubbles:true,cancelable:true})));
        } else if(act==='restored-click-edit'){
          await field.evaluate(n=>{n.value='k';});
          await press.click();
          await field.press('End');
          await page.keyboard.insertText('x');
        } else {
          await field.press('End');
          await page.keyboard.insertText('b');
          await field.evaluate((n,event)=>{n.value='abc';if(event)n.dispatchEvent(new InputEvent('input',{bubbles:true}));},act==='untrusted-input');
          await press.click();
        }
        origin.release();await page.waitForLoadState();
        if(act==='caret'){
          expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd,n.writes])).toEqual([1,1,0]);
          expect(await frame(page)).toEqual(['aXbc','abc','abc','1/0']);
        } else if(act.startsWith('forged'))expect(await frame(page)).toEqual(['','a','a','0/0']);
        else if(act==='silent after Save')expect(await frame(page)).toEqual(['saved','later','later','1/0']);
        else if(act==='silent-tail')expect(await frame(page)).toEqual(['a','a','a','1/0']);
        else if(act==='restored-click-edit')expect(await frame(page)).toEqual(['k','kx','kx','1/0']);
        else expect(await frame(page)).toEqual(['abc','abc','abc','1/0']);
      } finally {await browser.close().finally(origin.close);}
    },15000);
  }
}
