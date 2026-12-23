n.addEventListener('paste',e=>{
  const data=e.clipboardData;
  if(data?.files.length&&!data.getData('text/plain'))e.preventDefault();
},true);
