package app.lunta.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ExplanationsTest {
    @Test fun anotherServiceIsKnownByItsOrigin() {
        assertEquals("https://lab.example:8000", Explanations.customOrigin("https://Lab.example:8000/v1/"))
        assertEquals("https://lab.example", Explanations.customOrigin(" https://lab.example:443/v1/messages "))
        for (host in listOf("localhost", "[::1]", "127.0.0.1", "lab.local", "10.1.2.3", "172.31.0.1", "192.168.1.1")) {
            assertEquals("http://$host:8080", Explanations.customOrigin("http://$host:8080/v1"))
        }
    }

    @Test fun plainHttpOnlyOnTheLocalNetwork() {
        for (host in listOf("example.org", "10.1.2.3.example.org", "172.32.0.1", "192.169.1.1")) {
            assertNull(host, Explanations.customOrigin("http://$host/v1"))
        }
        assertNull(Explanations.customOrigin("https://user:pw@lab.example/v1"))
        assertNull(Explanations.customOrigin("lab.example/v1"))
        assertNull(Explanations.customOrigin(""))
    }
}
