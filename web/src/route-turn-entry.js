if(!routeBlur.arrival&&(traversing===true||traversing==='link'))
  return routeReceive(arguments);
/*split-blur{*/if(routeBlur.pending){
  routeBlur.steps.push(()=>turn(...arguments));
  return 'Deferred';
}/*}else{*//*}split-blur*/
