package io.astrbot.android

import android.app.Application
import android.view.View
import androidx.core.view.drawToBitmap
import androidx.compose.ui.platform.LocalView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w411dp-h891dp-mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LiquidDockTest {
    @get:Rule val rule = createComposeRule()

    @Test fun lensMovesOverContentBeforeReleaseCommitsTab() {
        val selections = mutableListOf<Int>()
        lateinit var surface: View
        rule.setContent {
            surface = LocalView.current
            var selected by remember { mutableStateOf(0) }
            BigFishTheme {
                Box(Modifier.fillMaxWidth().testTag("dock")) {
                    LiquidGlassBottomBar(listOf(0, 1, 2, 3), selected,
                        onSelect = { selections.add(it); selected = it },
                        label = { "Tab $it" }, icon = { i, _ -> Text("◆$i") })
                }
            }
        }
        val dock = rule.onNodeWithTag("dock")
        val before = rule.runOnIdle { surface.drawToBitmap() }
        dock.performTouchInput {
            down(Offset(width * .15f, height * .45f))
            moveTo(Offset(width * .45f, height * .45f))
            moveTo(Offset(width * .65f, height * .45f))
        }
        rule.runOnIdle { assertTrue(selections.isEmpty()) }
        val during = rule.runOnIdle { surface.drawToBitmap() }
        var changed = 0
        for (y in 0 until before.height) {
            for (x in before.width / 2 until before.width * 3 / 4) {
                if (before.getPixel(x, y) != during.getPixel(x, y)) changed++
            }
        }
        assertTrue("The dragged lens must change the pixels at its destination", changed > 100)
        dock.performTouchInput { up() }
        rule.runOnIdle { assertEquals(listOf(2), selections) }
        rule.onNodeWithText("Tab 1").performClick()
        rule.runOnIdle { assertEquals(listOf(2, 1), selections) }
    }
}
