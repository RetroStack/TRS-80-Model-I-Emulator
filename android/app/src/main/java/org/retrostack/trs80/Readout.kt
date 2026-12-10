package org.retrostack.trs80

import org.json.JSONArray
import org.json.JSONObject
import java.util.Collections

/**
 * JSON the library hands over, read.
 *
 * A readout that will not parse is a bug in the Rust side's contract, and was met with an empty
 * value and no word: a sheet drew nothing, or a default. The fallback is the same; the failure is
 * now said, once per readout, since most are read every few hundred milliseconds and a broken one
 * would otherwise fill the log.
 */
internal object Readout {
    private val said: MutableSet<String> = Collections.synchronizedSet(HashSet())

    /** Where a failure goes: the log, or a test's list. */
    @Volatile
    var sink: (String) -> Unit = { Diag.warn(it) }

    /** [json] as an object, or an empty one, said, when it is not one. */
    fun obj(name: String, json: String?): JSONObject {
        if (json == null) return JSONObject().also { failed(name, "the library gave no answer") }
        return runCatching { JSONObject(json) }.getOrElse { failed(name, it); JSONObject() }
    }

    /** [json] as an array, or an empty one, said, when it is not one. */
    fun arr(name: String, json: String?): JSONArray {
        if (json == null) return JSONArray().also { failed(name, "the library gave no answer") }
        return runCatching { JSONArray(json) }.getOrElse { failed(name, it); JSONArray() }
    }

    /** Say that [name] could not be read, the first time only. */
    fun failed(name: String, e: Throwable) = failed(name, e.message ?: e.javaClass.simpleName)

    fun failed(name: String, why: String) {
        if (said.add(name)) sink("the library's $name readout could not be read: $why")
    }
}
