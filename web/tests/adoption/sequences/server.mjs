import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {activationScript} from '../sites.mjs';
import {observe} from './observe.mjs';

export function serve(dir,shape,row,mutate=s=>s,ordinary=false) {
  const script=Promise.withResolvers(),tail=Promise.withResolvers(),image=Promise.withResolvers();
  const returned=Promise.withResolvers(),resumed=Promise.withResolvers(),requested=Promise.withResolvers();
  const imageURL="/image?"+crypto.randomUUID();
  let visits=0,prior;
  const original=readFileSync(join(dir,'index.html'),'utf8');
  const server=Bun.serve({hostname:'127.0.0.1',port:0,idleTimeout:30, async fetch(req){
    const path=new URL(req.url).pathname;
    if(path==='/returned'){returned.resolve(await req.text());return new Response(null,{status:204});}
    if(path==='/resumed'){resumed.resolve(await req.text());return new Response(null,{status:204});}
    if(path==='/outside')return new Response('Away',{headers:{'content-type':'text/html'}});
    if(path==='/image'){
      requested.resolve();await image.promise;
      return new Response('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>',{headers:{'content-type':'image/svg+xml','cache-control':'no-store'}});
    }
    if(path.startsWith('/list/'))return Response.json([]);
    if(path.startsWith('/regions/'))return new Response(Bun.file(join(dir,path)),{headers:{'content-type':'text/javascript'}});
    if(path!=='/')return new Response(null,{status:404});
    const back=visits++>0;
    const measured=back||row.back!=='recreated';
    let html=mutate(original.replaceAll('https://rows.example',server.url.origin));
    // The publication language has no label container. Give the fixture's
    // existing wrapper the native tag without changing its place in the tree.
    html=html.replace(/<div([^>]*data-testid="l\d+"[^>]*)>(<input[^>]*>)<\/div>/g,'<label$1>$2</label>');
    if(row.restore!=='native'&&row.back==='recreated')html=html.replace(/<(input|select)\b/g,'<$1 autocomplete="off"');
    const {start,bodyStart,end}=activationScript(html);
    const clear=shape.controls.findIndex(([k,r])=>r&&['text','password'].includes(k));
    const submit=shape.actions.includes('submit')?shape.controls.findIndex(([k])=>['text','password'].includes(k)):-1;
    const config={paced:ordinary&&back,resume:row.back==='retained'&&row.acts[row.resume],controls:shape.controls,reads:shape.reads,press:shape.press,normalizes:shape.normalizes,clear,submit,back,restore:row.restore,prior};
    const quiet=!row.acts.length&&(row.back!=='recreated'||row.quietDeparture);
    const before=html.slice(0,start).replace('</head>',
      (quiet?'<script>window.measureQuiet=true;document.currentScript.remove()</script>':'')+'<style>[data-testid=calls],[data-testid^=m]{position:absolute!important;clip-path:inset(100%);pointer-events:none}</style></head>')+(row.image&&measured?'<script>{const image=new Image();image.loading="eager";image.src="'+imageURL+'";document.head.append(image);document.currentScript.remove();}</script>':'')+
      '<script>('+observe.toString()+')('+JSON.stringify(config)+');document.currentScript.remove()</script>';
    const active=html.slice(start,bodyStart)+'window.observeBoundary();window.restoreBound();'+html.slice(bodyStart,end)+'\n;window.arrived=true;</script>';
    const headers={'content-type':'text/html'};
    if(row.back==='recreated')headers['cache-control']='no-store';
    return new Response(new ReadableStream({async start(body){
      const emit=s=>body.enqueue(new TextEncoder().encode(s));
      try{
        emit(before);
        if(measured)await script.promise;
        emit(active);
        if(measured&&(row.tail||ordinary&&back))await tail.promise;
        emit(html.slice(end+9));
      }catch(e){if(!req.signal.aborted)throw e;}finally{try{body.close();}catch{}}
    }}),{headers});
  }});
  return {url:server.url.href,requested:requested.promise,returned:returned.promise,resumed:resumed.promise,save:v=>prior=v,release:script.resolve,finish:tail.resolve,show:image.resolve,
    close(){script.resolve();tail.resolve();image.resolve();server.stop(true);}};
}
