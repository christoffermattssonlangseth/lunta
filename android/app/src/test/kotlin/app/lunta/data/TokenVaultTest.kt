package app.lunta.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import javax.crypto.KeyGenerator

class TokenVaultTest {
    @get:Rule val tmp = TemporaryFolder()

    private val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
    private val tokens = """{"access_token":"ya29.secret","refresh_token":"1//refresh","expires_at_ms":5}"""

    @Test fun keepsTheTokensEncrypted() {
        val f = tmp.root.resolve("google-tokens.enc")
        val v = TokenVault(f) { key }
        assertNull(v.read().value)
        assertNull(v.read().error)
        assertNull(v.write(tokens))
        assertEquals(tokens, v.read().value)
        val raw = String(f.readBytes(), Charsets.ISO_8859_1)
        assertFalse("the file holds no token in the clear", raw.contains("refresh") || raw.contains("ya29"))
        assertNull(v.delete())
        assertFalse(f.exists())
        assertNull(v.read().value)
    }

    @Test fun aChangedFileOrAnotherKeyIsAnErrorNotTheTokens() {
        val f = tmp.root.resolve("google-tokens.enc")
        assertNull(TokenVault(f) { key }.write(tokens))
        val other = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val r = TokenVault(f) { other }.read()
        assertNull(r.value)
        assertNotNull(r.error)
        val bytes = f.readBytes()
        bytes[bytes.size - 1] = (bytes[bytes.size - 1].toInt() xor 1).toByte()
        f.writeBytes(bytes)
        assertNotNull(TokenVault(f) { key }.read().error)
        f.writeBytes(byteArrayOf(1, 2, 3))
        assertNotNull(TokenVault(f) { key }.read().error)
    }

    @Test fun eachWriteUsesANewNonce() {
        val f = tmp.root.resolve("google-tokens.enc")
        val v = TokenVault(f) { key }
        v.write(tokens); val a = f.readBytes()
        v.write(tokens); val b = f.readBytes()
        assertTrue(!a.contentEquals(b))
        assertEquals(tokens, v.read().value)
    }
}
