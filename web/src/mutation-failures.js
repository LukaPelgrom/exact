function stopLanding() {
  if (wake !== null) clearTimeout(wake);
  wake = null;
  pumping = false;
  console.error('Mutation turn limit reached. Check for a cycle of sends between handlers.');
  return verdict = 'CommitRefused';
}

function recordReply(m, failure) {
  if (failure ? !m.failed : !m.then) return;
  if (m.completed) m.completed = [...m.completed, failure];
  if (!m.completed || !Number.isFinite(m.due)) m.due = sample();
}

function runReply(m) {
  const error = m.completed?.shift();
  if (m.completed?.length) m.due = sample();
  if (!error) return turn(m.then);
  return turn(mode => {
    m.failed(error, mode);
    edits = edits.filter(([i, value]) => {
      if (value !== null || mutations[writes[i]] !== m) return true;
      if (m.failure === error) m.failure = null;
      return false;
    });
  });
}

/*preparation{*/
const sends = [];
function send(index,source,args){
  sends.push([index, source, args]);
}

function startSend(m, head) {
  try {
    head.request = requestFor(head.source, head.args);
  } catch (error) {
    if (error?.cause !== 'refused' && error?.cause !== 'error') throw error;
    const failure = [error.cause, sourceNames[head.source] + ': ' + error.message, ''];
    if (conclude(m, head.number)) m.failure = failure;
    recordReply(m, failure);
    /*refresh{*/reconcile(head.mutation);/*}else{*//*}refresh*/
    return;
  }
  m.failure = null;
  m.active.push(head);
}
/*}else{*//*}preparation*/
