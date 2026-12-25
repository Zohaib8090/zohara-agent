package org.zohara.agent.pages

/** The rules of a chat title the person types (LIST-11); the same as the service's `chat_rename`: trimmed, white space collapsed, 1 to 80 characters, no control characters. */
object ChatTitle {
  const val MAX = 80
  const val INVALID = "Type a name of 1 to 80 characters."

  /** The cleaned title, or null when it cannot be used. */
  fun clean(raw: String): String? {
    if (raw.any { it.isISOControl() && !it.isWhitespace() }) return null
    val t = raw.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    if (t.isEmpty() || t.codePointCount(0, t.length) > MAX) return null
    return t
  }

  /** What the field keeps while typing: cuts at [MAX] characters. */
  fun limit(raw: String): String = if (raw.codePointCount(0, raw.length) <= MAX) raw else raw.substring(0, raw.offsetByCodePoints(0, MAX))
}
