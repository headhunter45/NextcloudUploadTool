package me.majinnaibu.nextcloudfoldersync.data

import uniffi.mobile_ffi.FilterAction
import uniffi.mobile_ffi.FilterRule

/**
 * Reads filter rules written one per line: a pattern to leave out, or `+ ` and a pattern to
 * include in spite of later rules. `- ` before a pattern to leave out is allowed.
 */
fun parseFilters(text: String): List<FilterRule> = text.lines().map { it.trim() }
    .filter { it.isNotEmpty() }
    .map { line ->
        when {
            line.startsWith("+ ") -> FilterRule(FilterAction.INCLUDE, line.drop(2).trim())
            line.startsWith("- ") -> FilterRule(FilterAction.EXCLUDE, line.drop(2).trim())
            else -> FilterRule(FilterAction.EXCLUDE, line)
        }
    }

/** Writes rules so that [parseFilters] reads them back. */
fun formatFilters(rules: List<FilterRule>): String = rules.joinToString("\n") { rule ->
    when {
        rule.action == FilterAction.INCLUDE -> "+ ${rule.pattern}"
        rule.pattern.startsWith("+ ") || rule.pattern.startsWith("- ") -> "- ${rule.pattern}"
        else -> rule.pattern
    }
}
