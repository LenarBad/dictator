package io.lenar.dictator.settings

import org.json.JSONArray
import java.net.HttpURLConnection
import java.net.URL

/**
 * Manual update check against GitHub Releases (tags `android-vX.Y.Z`).
 *
 * Called only when the user presses «Проверить обновления» in the setup
 * screen — the app otherwise stays offline. No auto-install: the user
 * downloads the APK from the release page, as with every sideload build.
 */
object UpdateChecker {
    private const val RELEASES_URL =
        "https://api.github.com/repos/LenarBad/dictator/releases?per_page=30"
    private const val TAG_PREFIX = "android-v"

    data class Result(
        val current: String,
        val latest: String,
        val available: Boolean,
        val url: String,
    )

    /** User-facing failure (network, rate limit, bad response). */
    class CheckFailed(message: String) : Exception(message)

    @Throws(Exception::class)
    fun check(currentVersionName: String): Result {
        val current = parseVersion(currentVersionName)
            ?: throw CheckFailed("Не удалось разобрать текущую версию")
        val connection = (URL(RELEASES_URL).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 10_000
            readTimeout = 15_000
            setRequestProperty("User-Agent", "Dictator-Android/$currentVersionName")
            setRequestProperty("Accept", "application/vnd.github+json")
        }
        try {
            val code = connection.responseCode
            if (code == HttpURLConnection.HTTP_FORBIDDEN || code == 429) {
                throw CheckFailed("GitHub ограничил число запросов. Попробуйте позже")
            }
            if (code != HttpURLConnection.HTTP_OK) {
                throw CheckFailed("GitHub вернул HTTP $code")
            }
            val body = connection.inputStream.bufferedReader().use { it.readText() }
            val releases = JSONArray(body)
            // The API returns releases newest-first, so the first match wins.
            for (index in 0 until releases.length()) {
                val release = releases.optJSONObject(index) ?: continue
                if (release.optBoolean("draft") || release.optBoolean("prerelease")) continue
                val tag = release.optString("tag_name")
                if (!tag.startsWith(TAG_PREFIX)) continue
                val latestName = tag.removePrefix(TAG_PREFIX)
                val latest = parseVersion(latestName) ?: continue
                if (compare(latest, current) <= 0) continue
                return Result(currentVersionName, latestName, true, release.optString("html_url"))
            }
            return Result(currentVersionName, currentVersionName, false, "")
        } finally {
            connection.disconnect()
        }
    }

    /** "0.2.2" → [0, 2, 2]; missing components default to 0. */
    private fun parseVersion(raw: String): IntArray? {
        val parts = raw.trim().split(".")
        if (parts.isEmpty()) return null
        val numbers = IntArray(3)
        for (index in 0 until minOf(parts.size, 3)) {
            numbers[index] = parts[index].takeWhile { it.isDigit() }.toIntOrNull() ?: return null
        }
        return numbers
    }

    private fun compare(a: IntArray, b: IntArray): Int {
        for (index in a.indices) {
            if (a[index] != b[index]) return a[index].compareTo(b[index])
        }
        return 0
    }
}