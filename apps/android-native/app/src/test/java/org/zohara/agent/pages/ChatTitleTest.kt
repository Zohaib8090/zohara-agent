package org.zohara.agent.pages

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** LIST-11: the same title rules as the service's `chat_rename`. */
class ChatTitleTest {
  @Test fun trimsAndCollapsesWhiteSpace() {
    assertEquals("a b c", ChatTitle.clean("  a \t b\n\nc  "))
  }
  @Test fun emptyOrBlankIsRefused() {
    assertNull(ChatTitle.clean("")); assertNull(ChatTitle.clean("  \n "))
  }
  @Test fun eightyCharactersPassEightyOneDoNot() {
    assertEquals(80, ChatTitle.clean("x".repeat(80))?.length)
    assertNull(ChatTitle.clean("x".repeat(81)))
  }
  @Test fun lengthIsCountedInCharactersNotUtf16Units() {
    val emoji = "😀".repeat(80)
    assertEquals(emoji, ChatTitle.clean(emoji))
    assertNull(ChatTitle.clean(emoji + "x"))
  }
  @Test fun controlCharactersAreRefused() {
    assertNull(ChatTitle.clean("a\u0000b")); assertNull(ChatTitle.clean("a\u001Bb")); assertNull(ChatTitle.clean("a\u007Fb"))
  }
  @Test fun limitCutsTypingAtEighty() {
    assertEquals(80, ChatTitle.limit("y".repeat(200)).length)
    assertEquals("short", ChatTitle.limit("short"))
  }
}
