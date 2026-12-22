package io.lenar.dictator.tile

import org.junit.Assert.assertEquals
import org.junit.Test

class TranscriptMergeTest {

    @Test
    fun freshReplacesOldText() {
        assertEquals(
            "новая запись",
            TranscriptMerge.merge("старый текст", "новая запись", RerunMode.FRESH, 0),
        )
    }

    @Test
    fun freshTrimsAndCollapses() {
        assertEquals(
            "раз два",
            TranscriptMerge.merge("старое", "  раз   два  ", RerunMode.FRESH, 0),
        )
    }

    @Test
    fun continueEndAppendsWithSpace() {
        assertEquals(
            "привет мир",
            TranscriptMerge.merge("привет", "мир", RerunMode.CONTINUE_END, 0),
        )
    }

    @Test
    fun continueEndOnEmptyBaseIsJustAddition() {
        assertEquals("мир", TranscriptMerge.merge("", "мир", RerunMode.CONTINUE_END, 0))
    }

    @Test
    fun continueCursorInsertsMidText() {
        assertEquals(
            "привет большой мир",
            TranscriptMerge.merge("привет мир", "большой", RerunMode.CONTINUE_CURSOR, 6),
        )
    }

    @Test
    fun continueCursorAtStart() {
        assertEquals(
            "новый привет",
            TranscriptMerge.merge("привет", "новый", RerunMode.CONTINUE_CURSOR, 0),
        )
    }

    @Test
    fun continueCursorAtEndMatchesEndMode() {
        assertEquals(
            "привет мир",
            TranscriptMerge.merge("привет", "мир", RerunMode.CONTINUE_CURSOR, 6),
        )
    }

    @Test
    fun continueCursorClampsOutOfRange() {
        assertEquals(
            "привет мир",
            TranscriptMerge.merge("привет", "мир", RerunMode.CONTINUE_CURSOR, 999),
        )
    }

    @Test
    fun emptyAdditionKeepsBaseUntouched() {
        assertEquals("  исходный   текст  ", TranscriptMerge.merge("  исходный   текст  ", "", RerunMode.CONTINUE_END, 0))
        assertEquals("база", TranscriptMerge.merge("база", "   ", RerunMode.CONTINUE_CURSOR, 2))
    }

    @Test
    fun noDoubleSpacesAroundInsertion() {
        assertEquals(
            "раз два три",
            TranscriptMerge.merge("раз  три", "два", RerunMode.CONTINUE_CURSOR, 4),
        )
    }

    @Test
    fun continueCursorOnEmptyBaseIsJustAddition() {
        assertEquals("мир", TranscriptMerge.merge("", "мир", RerunMode.CONTINUE_CURSOR, 0))
    }
}