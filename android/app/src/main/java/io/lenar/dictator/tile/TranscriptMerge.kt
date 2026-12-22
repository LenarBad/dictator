package io.lenar.dictator.tile

/** What to do with the already transcribed text when recording starts again. */
internal enum class RerunMode {
    /** Discard the old text; the new result replaces it. */
    FRESH,

    /** Insert the new text where the cursor was in the old text. */
    CONTINUE_CURSOR,

    /** Append the new text to the end of the old text. */
    CONTINUE_END,
}

/**
 * Pure merge of a new dictation result with the text already on screen.
 * Kept free of Android types so it stays unit-testable.
 */
internal object TranscriptMerge {
    private val SPACES = Regex("\\s+")

    /**
     * @param base text shown before the new recording (may be empty)
     * @param addition fresh recognition result
     * @param cursor insertion point inside [base], used by [RerunMode.CONTINUE_CURSOR]
     */
    fun merge(base: String, addition: String, mode: RerunMode, cursor: Int): String {
        val add = addition.trim()
        return when (mode) {
            RerunMode.FRESH -> collapse(add)
            else -> {
                if (add.isEmpty()) return base
                val pos = cursor.coerceIn(0, base.length)
                val merged =
                    if (mode == RerunMode.CONTINUE_CURSOR) {
                        base.substring(0, pos) + " " + add + " " + base.substring(pos)
                    } else {
                        base + " " + add
                    }
                collapse(merged)
            }
        }
    }

    private fun collapse(text: String): String = SPACES.replace(text, " ").trim()
}