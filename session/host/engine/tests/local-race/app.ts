// Exercise the local call protocol without an external bundler.
const pending = new Map<string, (value: string) => void>()

function call(name: string) {
  return new Promise<string>(resolve => {
    const id = __exact_turn_host("local/label#" + name, "{}")
    pending.set(id, resolve)
  })
}

export function load() {
  return Promise.race([call("read"), call("other")])
}

export function __exactLocalPump() {
  const reply = __exact_turn_host("poll", "")
  if (!reply) return false
  const [id, value] = reply.split(":+")
  pending.get(id)!(JSON.parse(value))
  return true
}
