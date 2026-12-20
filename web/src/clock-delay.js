function clockDelay(ms) {
  if (!Number.isInteger(ms) || ms < 1 || ms > 4294967295)
    throw Error('TaskInterval: use a whole number of milliseconds from 1 to 4294967295');
  return ms;
}
