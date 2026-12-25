package org.zohara.agent.pages

import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.input.ImeAction
import kotlinx.coroutines.launch
import org.zohara.agent.core.design.PrimaryButton
import org.zohara.agent.core.design.SecondaryButton
import org.zohara.agent.core.design.ZoBottomSheet
import org.zohara.agent.core.design.ZoTextField

/**
 * The sheet that renames a chat (LIST-11): a field with the current title, Cancel and Save; the keyboard's Done saves too.
 * [onSave] gets the typed text and answers null when it worked (the sheet is closed by the caller) or a sentence to show under the field.
 */
@Composable
fun RenameChatSheet(current: String, onDismiss: () -> Unit, onSave: suspend (String) -> String?) {
  var text by remember { mutableStateOf(current) }
  var error by remember { mutableStateOf<String?>(null) }
  var busy by remember { mutableStateOf(false) }
  val scope = rememberCoroutineScope()
  val focus = remember { FocusRequester() }
  val usable = ChatTitle.clean(text) != null
  fun save() {
    if (busy) return
    if (!usable) { error = ChatTitle.INVALID; return }
    busy = true
    scope.launch { error = onSave(text); busy = false }
  }
  LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
  ZoBottomSheet(
    title = "Rename chat",
    onDismiss = onDismiss,
    footer = {
      SecondaryButton("Cancel", onDismiss)
      PrimaryButton("Save", ::save, enabled = usable && !busy)
    },
  ) {
    ZoTextField(
      text, { text = ChatTitle.limit(it); error = null },
      placeholder = "Chat name",
      isError = error != null,
      hint = error,
      keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
      keyboardActions = KeyboardActions(onDone = { save() }),
      focusRequester = focus,
    )
  }
}
