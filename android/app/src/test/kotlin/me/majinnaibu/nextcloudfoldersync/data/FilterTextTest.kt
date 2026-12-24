package me.majinnaibu.nextcloudfoldersync.data

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mobile_ffi.FilterAction.EXCLUDE
import uniffi.mobile_ffi.FilterAction.INCLUDE
import uniffi.mobile_ffi.FilterRule

class FilterTextTest {
    @Test
    fun readsWhatUsersType() {
        assertEquals(
            listOf(FilterRule(EXCLUDE, "*.mp4"), FilterRule(INCLUDE, "keep.tmp"), FilterRule(EXCLUDE, "Drafts/")),
            parseFilters(" *.mp4\n\n+ keep.tmp\n- Drafts/  \n"),
        )
        assertEquals(emptyList<FilterRule>(), parseFilters(" \n"))
    }

    @Test
    fun writesWhatItReads() {
        val rules = listOf(
            FilterRule(EXCLUDE, "*.mp4"),
            FilterRule(INCLUDE, "a b"),
            FilterRule(EXCLUDE, "+ odd"),
            FilterRule(EXCLUDE, "- odd"),
        )
        assertEquals("*.mp4\n+ a b\n- + odd\n- - odd", formatFilters(rules))
        assertEquals(rules, parseFilters(formatFilters(rules)))
    }
}
