function httpFailure(body,message/*refusal{*/,source/*}else{*//*}refusal*/){
  let data;
  try{data=JSON.parse(body)}catch{}
  /*refusal{*/const field=refusalFields[source];
  const object=data&&typeof data==='object'&&!Array.isArray(data);
  const read=k=>object&&Object.hasOwn(data,k)&&typeof data[k]==='string'?data[k]:'';
  const reason=read('reason')||(field?read(field):'');
  /*}else{*/const reason=data&&Object.hasOwn(data,'reason')&&typeof data.reason==='string'?data.reason:'';
  /*}refusal*/return [reason||'error',message,reason];
}
