function controlNumber(value,step,min,max){
const trim=s=>s?.replace(/^\p{space}+|\p{space}+$/gu,'');
const number=(s,f)=>/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(s)&&isFinite(s)?+s:f;
const lo=number(trim(min),0),hi=Math.max(lo,number(trim(max),100)),clamped=Math.min(hi,Math.max(lo,Number(value)));
step=trim(step);if(/^any$/i.test(step))return clamped;
const size=number(step)>0?+step:1;
const round=x=>Math.round(Math.abs(x)*1e9)/1e9*Math.sign(x);
let x=lo+Math.floor((clamped-lo)/size+0.5)*size;
if(x>hi&&(round(x)!==hi||round(lo)!==lo||round(size)!==size))x-=size;
return Math.min(hi,Math.max(lo,round(x)));
}
