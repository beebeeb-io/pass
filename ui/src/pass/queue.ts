/** One promise queue: a second call never enters while one runs; an error does not stall the queue. */
export function createQueue(): <T>(fn: () => Promise<T>) => Promise<T> {
  let tail: Promise<unknown> = Promise.resolve()
  return <T>(fn: () => Promise<T>): Promise<T> => {
    const run = tail.then(fn, fn)
    tail = run.then(() => undefined, () => undefined) // the queue keeps no answer: it can hold a whole vault
    return run
  }
}
