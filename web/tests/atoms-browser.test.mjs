import {expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {site} from './adoption/sites.mjs';
import {webPublisher} from './support/browser.mjs';

const cli=webPublisher(process.env.EXACT_WEB_PUBLISHER);
const face=(source,label)=>`AtomFace(source="${source}", label="${label}", icon="", title="", color="", backgroundColor="", direction="", ariaLabel="")`;
const mention=face('@ada','Ada'),mentionFaces=`[${mention}]`;
const recipients=`
  state draft = "Hi @ada now"
  state faces: AtomFace[] = ${mentionFaces}`;

// Hold the activation script so the browser can edit the original textarea.
async function atomPage(source,run,{kind='mention prefix="@"',routes='',onEdit='',cold=false,reload=false}={}){
  const app=mkdtempSync(join(tmpdir(),'exact-atom-start-')),out=join(app,'site');
  let browser,server;
  try{
    writeFileSync(join(app,'app.json'),JSON.stringify({name:'Tokens',app:{name:'Tokens',id:'dev.exact.tokens'}}));
    writeFileSync(join(app,'app.contract'),`${routes}atom ${kind}
component Tokens:
  action edit(v: string):
    draft = v${onEdit}
${source}`);
    const built=Bun.spawnSync([cli,'--static-web','build',app,'--out',out,'--json',...(cold?['--dev']:[])]);
    expect(built.exitCode,built.stdout.toString().slice(0,1200)).toBe(0);
    server=site(out,reload?'back':'script');
    browser=await suiteBrowser();
    const page=await browser.newPage(),errors=[];
    page.setDefaultTimeout(4000);
    page.on('pageerror',error=>errors.push(error.message));
    if(cold)await page.addInitScript(()=>{
      globalThis.exactSessionCold=true;
      WebAssembly.instantiate=()=>new Promise(()=>{});
    });
    if(reload){
      await page.goto(server.url);
      await page.reload({waitUntil:'commit'});
    }else await page.goto(server.url,{waitUntil:'commit'});
    await server.requested;
    await run(page,page.getByLabel('Draft'),async()=>{
      server.release();
      await page.waitForLoadState('load');
    },app);
    expect(errors).toEqual([]);
  }finally{
    server?.close();
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
}

for(const markdown of [false,true])test('atom faces preserve the source selection, markdown='+markdown,async()=>{
  const source=markdown?'**hi @ada there** tail':'🐈 *word* for @ada there\n# not a heading';
  await atomPage(`
  state draft = ${JSON.stringify(source)}
  state faces: AtomFace[] = []
  state selected = ""
  state formats = ""
  action pick(s: MarkdownSelection):
    selected = s.atom
    formats = s.formats
  action clear:
    faces = []
  view:
    column:
      textarea aria-label="Draft" value=draft input=edit${markdown?' markup="markdown"':''} atoms="mention" atomFaces=faces select=pick
      text draft testId="out"
      text selected testId="selected"
      text formats testId="formats"
      button "Clear" press=clear
      button "Show" press=edit(draft)
`,async(page,field,activate,app)=>{
    for(const host of ['ios','android','macos','linux']){
      const checked=Bun.spawnSync([cli,'check',host,'--json'],{cwd:app});
      expect(checked.exitCode).toBe(1);
      expect(checked.stdout.toString()).toContain('Remove `atoms`');
    }
    if(!markdown){
      const path=join(app,'app.contract'),code=readFileSync(path,'utf8');
      writeFileSync(path,code.replace(' atoms=', ' markup="none" atoms='));
      expect(Bun.spawnSync([cli,'check','web','--json'],{cwd:app}).exitCode).toBe(0);
    }
    await activate();
    const pill=field.locator('[data-exact-atom]');
    await field.focus();
    await field.evaluate(n=>getSelection().collapse(n,n.childNodes.length));
    await page.keyboard.insertText('x');
    await pill.waitFor({timeout:4000});
    expect(await pill.textContent()).toBe('Ada');
    expect(await field.evaluate(n=>n.selectionStart)).toBe(source.length+1);
    await page.keyboard.insertText('y');
    const text=source+'xy';
    expect(await page.getByTestId('out').textContent()).toBe(text);
    expect(await field.textContent()).toBe(text.replace('@ada','Ada').replaceAll('**',''));
    const at=text.indexOf('@ada');
    if(!markdown){
      expect(await field.getByRole('button').count()).toBe(0);
      await pill.click();
      expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd])).toEqual([at,at+4]);
      await page.getByTestId('selected').filter({hasText:'@ada'}).waitFor();
      expect(await field.evaluate(n=>{
        const copy=new ClipboardEvent('copy',{cancelable:true,clipboardData:new DataTransfer()});
        n.dispatchEvent(copy);
        return copy.clipboardData.getData('text/plain');
      })).toBe('@ada');
      await field.press('Backspace');
      expect(await field.evaluate(n=>n.value)).toBe(text.replace('@ada',''));
      await field.press('ControlOrMeta+z');
      expect(await field.evaluate(n=>n.value)).toBe(text);
      await field.evaluate(n=>n.setSelectionRange(n.value.length,n.value.length));
      await field.press('Enter');
      expect(await field.evaluate(n=>n.value)).toBe(text+'\n');
    }
    await field.evaluate((n,at)=>n.setSelectionRange(at+5,at+10,'backward'),at);
    await page.getByText('Clear').evaluate(n=>n.click());
    expect(await pill.count()).toBe(0);
    expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd,n.selectionDirection,getSelection().toString()]))
      .toEqual([at+5,at+10,'backward','there']);
    await field.evaluate((n,at)=>n.setSelectionRange(at+2,at+10,'backward'),at);
    await page.getByText('Show').evaluate(n=>n.click());
    expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd,n.selectionDirection,getSelection().toString()]))
      .toEqual([at,at+10,'backward','Ada there']);
    if(markdown){
      await pill.click();
      await page.getByTestId('selected').filter({hasText:'@ada'}).waitFor();
      expect([await pill.evaluate(n=>getComputedStyle(n).fontWeight),await page.getByTestId('formats').textContent()])
        .toEqual(['700','bold']);
    }
  },{kind:'mention prefix="@"'+(markdown?'':' role="none"'),onEdit:`\n    faces = ${mentionFaces}`});
},30000);

test('a link atom keeps only the formats common to its label',()=>atomPage(`
  state draft = "*word* [**file** name](path) [**bold**](path) **@ada** \\n# @ada now"
  state files: AtomFace[] = [${face('[**file** name](path)','PDF')}, ${face('[**bold**](path)','Bold')}, ${mention}]
  state facts = ""
  action pick(s: MarkdownSelection):
    facts = s.formats + "/" + s.link + "/" + s.mixed.toString()
  view:
    column:
      textarea aria-label="Draft" markup="markdown" atoms="mention file" atomFaces=files input=edit value=draft select=pick
      text facts testId="facts"
`,async(page,field,activate)=>{
  await activate();
  const pill=field.getByRole('link',{name:'PDF'});
  await pill.click();
  const facts=page.getByTestId('facts');
  await facts.filter({hasText:'path'}).waitFor();
  expect(await facts.textContent()).toBe('link/path/false');
  expect(await field.locator('[data-exact-atom]').evaluateAll(nodes=>nodes.map(n=>{
    const style=getComputedStyle(n);
    return [n.textContent,style.fontStyle,style.fontWeight];
  }))).toEqual([['PDF','normal','400'],['Bold','normal','700'],['Ada','normal','700']]);
  expect(await field.textContent()).toBe('word PDF Bold @ada \nAda now');
},{kind:'file link="relative" role="link"\natom mention prefix="@"'}),15000);

for(const early of [false,true])test('an atom label appears before focus, early edit='+early,()=>atomPage(`${recipients}
  view:
    column:
      textarea aria-label="Draft" atoms="mention" atomFaces=faces input=edit value=draft
      text draft testId="draft"
${'      text "Item"\n'.repeat(50)}`,async(page,field,activate)=>{
  if(early)await field.evaluate(n=>{n.value+='!';n.dispatchEvent(new InputEvent('input',{bubbles:true}))});
  await activate();
  await field.locator('[data-exact-atom]').waitFor();
  const draft='Hi @ada now'+(early?'!':'');
  expect(await page.getByTestId('draft').textContent()).toBe(draft);
  expect(await field.evaluate(n=>[n.value,n.textContent])).toEqual([draft,draft.replace('@ada','Ada')]);
}),15000);

for(const list of [false,true])test('inspect the atom field and its sibling before the parser loads, list='+list,()=>atomPage(`${recipients}
${list?'  resource time = exactTime()':''}
  view:
    column:
      textarea aria-label="Draft" testId="field" atoms="mention" atomFaces=faces input=edit value=draft
      text draft testId="out"
${list?'      for key in ["a","b"] key=key:\n        text `${key} ${time.utcOffset}`':''}
`,async(page,field,activate,app)=>{
  await activate();
  expect(await field.evaluate(n=>n.localName)).toBe('div');
  const source=readFileSync(join(app,'app.contract'),'utf8');
  expect(await page.evaluate(()=>['field','out'].map(id=>document.body.sessionHost.inspect(id).site.source.start)))
    .toEqual([source.indexOf('textarea '),source.indexOf('text draft')]);
},{cold:true}),15000);

test('typing in a persisted atom field during reload delivers the edit once',()=>atomPage(`
  state draft = "Hi @ada now" persist
  state calls = 0
  view:
    column:
      textarea aria-label="Draft" atoms="mention" atomFaces=${mentionFaces} input=edit value=draft
      text draft testId="out"
      text calls.toString() testId="calls"
`,async(page,field,activate)=>{
  await field.evaluate(n=>{n.focus();n.setSelectionRange(n.value.length,n.value.length)});
  await page.keyboard.insertText('!');
  await activate();
  await field.locator('[data-exact-atom]').waitFor();
  expect(await field.evaluate(n=>n.value)).toBe('Hi @ada now!');
  expect(await page.getByTestId('out').textContent()).toBe('Hi @ada now!');
  expect(await page.getByTestId('calls').textContent()).toBe('1');
},{reload:true,onEdit:'\n    calls = calls + 1'}),15000);

test('an unbound atom field keeps its labels across a turn',()=>atomPage(`${recipients}
  view:
    column:
      textarea aria-label="Draft" atoms="mention" atomFaces=faces
      button "Send" press=edit("Sent")
      text draft testId="draft"
`,async(page,field,activate)=>{
  await activate();
  await field.focus();
  await page.keyboard.insertText('Hi @ada now');
  await page.getByText('Send').click();
  expect(await page.getByTestId('draft').textContent()).toBe('Sent');
  await field.locator('[data-exact-atom]').waitFor();
}),15000);

test('a Markdown block moves with its atom, and a plain atom field keeps its text',()=>atomPage(`
  state draft = "Hi @ada now\\n\\nlast"
  state note = "Hi @ada now\\n\\nlast"
  state faces: AtomFace[] = ${mentionFaces}
  action down(id: string):
    format(id, "moveBlockDown")
  view:
    column:
      textarea id="draft" aria-label="Draft" markup="markdown" atoms="mention" atomFaces=faces input=edit value=draft
      textarea id="note" aria-label="Note" atoms="mention" atomFaces=faces value=note
      button "Down" press=down("draft") tabindex=-1
      button "Note down" press=down("note") tabindex=-1
`,async(page,field,activate)=>{
  await activate();
  const note=page.getByLabel('Note',{exact:true});
  for(const [editor,button,text] of [[field,'Down','last\n\nHi @ada now'],[note,'Note down','Hi @ada now\n\nlast']]){
    await editor.locator('[data-exact-atom]').waitFor();
    await editor.evaluate(n=>{n.focus();n.setSelectionRange(0,0)});
    await page.getByRole('button',{name:button,exact:true}).evaluate(n=>n.click());
    expect(await editor.evaluate(n=>n.value)).toBe(text);
    expect(await editor.locator('[data-exact-atom]').textContent()).toBe('Ada');
  }
}),15000);

const saveDraft=`  state sent = ""
  action save:
    sent = draft`;

test('an early save reads the atom field between edits',()=>atomPage(`
  state draft = "A"
${saveDraft}
  view:
    column:
      textarea aria-label="Draft" atoms="mention" input=edit value=draft
      button "Save" press=save
      text draft testId="draft"
      text sent testId="sent"
`,async(page,field,activate)=>{
  const append=async text=>{
    await field.evaluate(n=>{n.focus();n.setSelectionRange(n.value.length,n.value.length)});
    await page.keyboard.insertText(text);
  };
  await append('B');
  await page.getByRole('button',{name:'Save'}).press('Enter');
  await append('C');
  await activate();
  expect(await page.getByTestId('draft').textContent()).toBe('ABC');
  expect(await page.getByTestId('sent').textContent()).toBe('AB');
}),15000);

for(const late of [false,true])test('plain atoms next to a Markdown editor, late mount='+late,()=>atomPage(`
  state draft = "*word* for @ada there"
  state other = "**Hi @ada there**"
  state faces: AtomFace[] = ${mentionFaces}
  state editing = ${!late}
  action open:
    editing = true
  action write(v: string):
    other = v
  view:
    column:
      textarea aria-label="Other" markup="markdown" atoms="mention" atomFaces=faces value=other input=write
${late?'      button "New" press=open':''}
      if editing:
        textarea aria-label="Draft" atoms="mention" atomFaces=faces input=edit value=draft
      text draft testId="draft"
`,async(page,field,activate)=>{
  if(!late)await field.evaluate(n=>{n.focus();n.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true}))});
  await activate();
  await page.getByLabel('Other').locator('[data-exact-atom]').waitFor();
  if(late){
    await page.getByText('New').click();
    await field.evaluate(n=>{n.focus();n.setSelectionRange(1,5)});
    await field.press('Backspace');
    expect(await page.getByTestId('draft').textContent()).toBe('** for @ada there');
  }else{
    await field.evaluate(n=>{
      n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true}));
      n.blur();n.focus();n.setSelectionRange(7,10);
    });
    await field.press('Control+b');
    expect(await field.inputValue()).toBe('*word* for @ada there');
  }
}),15000);

test('a reply carries the caret and keeps the atom edit undoable',()=>atomPage(`
  state draft = "Hi @ada now"
  action reply:
    draft = "Hi\\u000d\\n\\u000d@ada xnow"
  view:
    column:
      textarea aria-label="Draft" atoms="mention" atomFaces=${mentionFaces} input=edit value=draft
      button "Reply" press=reply
      button "Clear" press=edit("")
`,async(page,field,activate)=>{
  await activate();
  await field.locator('[data-exact-atom]').waitFor();
  await field.evaluate(n=>{
    n.focus();n.setSelectionRange(8,8);
    n.draws=0;
    new MutationObserver(list=>n.draws+=list.length).observe(n,{childList:true});
  });
  await page.keyboard.insertText('x');
  expect(await field.evaluate(n=>n.draws)).toBe(1);
  await page.getByText('Reply').evaluate(n=>n.click());
  const read=()=>field.evaluate(n=>[n.value,n.selectionStart,n.selectionEnd]);
  expect(await read()).toEqual(['Hi\n\n@ada xnow',10,10]);
  await field.press('ControlOrMeta+z');
  expect(await read()).toEqual(['Hi @ada now',8,8]);
  await field.press('ControlOrMeta+Shift+z');
  expect(await read()).toEqual(['Hi\n\n@ada xnow',10,10]);
  await field.evaluate(n=>n.setSelectionRange(9,13,'backward'));
  await page.getByText('Clear').evaluate(n=>n.click());
  expect(await read()).toEqual(['',0,0]);
  expect(await field.evaluate(n=>n.selectionDirection)).toBe('forward');
  await page.getByText('Reply').evaluate(n=>n.click());
  expect(await read()).toEqual(['Hi\n\n@ada xnow',0,0]);
}),15000);

const routes=`routes nav:
  tab home "/" render=build:
    detail "/detail" render=build
  notfound render=build

`;
for(const action of ['Open','Close'])test('a covered or removed pane releases its atom field on '+action,()=>atomPage(`${recipients}
  state showing = true
  action open:
    nav = push(nav, path("detail"))
  action close:
    showing = false
  view:
    main navigationKey=\`\${top(nav).id}\` navigationBack="back":
      for visit in stack(nav) key=visit.id:
        column navigationKey=\`\${visit.id}\`:
          if visit.name == "home":
            button "Open" press=open
            button "Close" press=close
            if showing:
              column:
                textarea aria-label="Draft" atoms="mention" atomFaces=faces input=edit change=edit value=draft
          if visit.name == "detail":
            text "Details"
`,async(page,field,activate)=>{
  await activate();
  await field.locator('[data-exact-atom]').waitFor();
  const original=await field.elementHandle();
  await original.evaluate(n=>{n.value+='!';n.dispatchEvent(new InputEvent('input',{bubbles:true}))});
  expect(await original.evaluate(n=>n._offer?.value)).toBe('Hi @ada now!');
  await page.getByText(action).evaluate(n=>n.click());
  if(action==='Open')await page.getByText('Details').waitFor();
  expect(await original.evaluate(n=>[!!n.closest('[inert]'),!!n._retired,!!n._offer]))
    .toEqual([action==='Open',action==='Close',false]);
},{routes}),15000);

test('a routed atom field reports silent edits on departure and return',()=>atomPage(`${recipients}
${saveDraft}
  state other = ""
  action write(v: string):
    other = v
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow:
      link "Compose" href=path("detail")
      input aria-label="Other" value=other input=write
      button "Save" press=save
      text draft testId="draft"
      if top(nav).name == "detail":
        textarea aria-label="Draft" atoms="mention" atomFaces=faces input=edit value=draft
`,async(page,field,activate)=>{
  await activate();
  const root=await page.locator('main').elementHandle();
  await page.getByText('Compose').click();
  await field.locator('[data-exact-atom]').waitFor();
  expect(await root.evaluate(n=>n.isConnected)).toBe(true);
  for(const type of ['pageshow','pagehide']){
    await field.evaluate((n,type)=>{
      n.value=type+' @ada now';
      if(type==='pageshow')Object.defineProperty(performance,'getEntriesByType',{value:()=>[{type:'back_forward'}]});
      window.dispatchEvent(new PageTransitionEvent(type));
    },type);
    expect(await page.getByTestId('draft').textContent()).toBe(type+' @ada now');
  }
},{routes}),15000);
