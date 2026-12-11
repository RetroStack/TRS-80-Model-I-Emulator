package org.retrostack.trs80

import org.json.JSONArray
import org.json.JSONObject

/** Every object in the array, in order: the walk every readout of a list makes. */
internal fun JSONArray.objects(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }

/** The string at [key], or null for a JSON null or no such key. */
internal fun JSONObject.text(key: String): String? = if (isNull(key)) null else optString(key)
