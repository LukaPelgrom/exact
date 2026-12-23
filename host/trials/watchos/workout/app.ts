export function totalReps(reps: number[]): number {
  return reps.reduce((total, count) => total + count, 0);
}
