type Exchange = { question: string, reply: string }
type Transcript = { text: string, error: string }

export function transcript(pairs: readonly Exchange[], markdown: boolean): Transcript {
  const messages: { role: string, content: string }[] = []
  for (const pair of pairs) {
    if (pair.question.includes("\u0000") || pair.reply.includes("\u0000")) {
      return { text: "", error: "Cannot export messages containing null characters." }
    }
    if (pair.question.length > 16384 || pair.reply.length > 16384) {
      return { text: "", error: "Export supports messages up to 16,384 UTF-16 units each." }
    }
    messages.push({ role: "user", content: pair.question })
    messages.push({ role: "assistant", content: pair.reply })
  }
  const text = markdown
    ? pairs.map(pair => `## You\n\n${pair.question}\n\n## Assistant\n\n${pair.reply}\n`).join("\n")
    : JSON.stringify({ messages })
  let bytes = 0
  for (let i = 0; i < text.length; i++) {
    const unit = text.charCodeAt(i)
    // The host supplies Unicode text. Each half of a surrogate pair costs two bytes.
    bytes += unit < 128 ? 1 : unit < 2048 || (unit >= 0xd800 && unit <= 0xdfff) ? 2 : 3
    if (bytes > 65536) {
      return { text: "", error: "The complete file exceeds 64 KiB. No messages were removed." }
    }
  }
  return { text, error: "" }
}
