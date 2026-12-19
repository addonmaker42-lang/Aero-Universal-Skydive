package com.aero

import android.app.Activity
import android.graphics.Typeface
import android.os.Bundle
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** Milestone-2 shell: proves the Kotlin -> JNI -> Rust path works. No agent features yet. */
class MainActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = (16 * resources.displayMetrics.density).toInt()

        val title = TextView(this).apply {
            text = "Aero"
            textSize = 28f
            setTypeface(typeface, Typeface.BOLD)
        }
        val status = TextView(this).apply { text = RustBridge.version() }
        val input = EditText(this).apply {
            setText("""{"action":"tap","coordinates":{"x":250,"y":500},"reason":"Select the search field"}""")
            textSize = 13f
        }
        val output = TextView(this).apply {
            textSize = 13f
            setTextIsSelectable(true)
        }
        val button = Button(this).apply {
            text = "Validate action (Rust)"
            setOnClickListener {
                val m = resources.displayMetrics
                output.text = RustBridge.validateAction(
                    input.text.toString(), m.widthPixels, m.heightPixels
                )
            }
        }

        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            fitsSystemWindows = true
            addView(title)
            addView(status)
            addView(input)
            addView(button)
            addView(output)
        }
        setContentView(ScrollView(this).apply { addView(column) })
    }
}
