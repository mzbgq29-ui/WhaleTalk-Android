package io.astrbot.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RuntimeDnsPolicyTest {
    @Test fun selectsActiveSystemDnsPlusDomesticFallbacksWithinGlibcLimit() {
        val selected = RuntimeDnsPolicy.selectNameservers(listOf("192.168.1.1", "10.0.0.1", "10.0.0.2"))
        assertEquals(listOf("192.168.1.1", "10.0.0.1", "119.29.29.29"), selected)
        val singleSystem = RuntimeDnsPolicy.selectNameservers(listOf("192.168.1.1"))
        assertEquals(listOf("192.168.1.1", "119.29.29.29", "223.5.5.5"), singleSystem)
    }

    @Test fun filtersInvalidLoopbackAndLinkLocalAddresses() {
        val selected = RuntimeDnsPolicy.selectNameservers(
            listOf("127.0.0.1", "0.0.0.0", "::1", "fe80::1%wlan0", "bad dns\nnameserver 9.9.9.9", "2400:3200::1"),
        )
        assertEquals(listOf("2400:3200::1", "119.29.29.29", "223.5.5.5"), selected)
    }

    @Test fun fallsBackToDomesticAndGlobalServersWhenSystemDnsEmpty() {
        val rendered = RuntimeDnsPolicy.renderResolvConf(emptyList())
        assertTrue(rendered.contains("options timeout:2 attempts:3\n"))
        assertTrue(rendered.contains("nameserver 119.29.29.29\n"))
        assertTrue(rendered.contains("nameserver 223.5.5.5\n"))
        assertTrue(rendered.contains("nameserver 8.8.8.8\n"))
    }

    @Test fun validatesMachineIdFormat() {
        assertTrue(RuntimeDnsPolicy.isValidMachineId("a1b2c3d4e5f60718293a4b5c6d7e8f90\n"))
        assertFalse(RuntimeDnsPolicy.isValidMachineId(null))
        assertFalse(RuntimeDnsPolicy.isValidMachineId(""))
        assertFalse(RuntimeDnsPolicy.isValidMachineId("0".repeat(32)))
        assertFalse(RuntimeDnsPolicy.isValidMachineId("A1B2C3D4E5F60718293A4B5C6D7E8F90"))
        assertFalse(RuntimeDnsPolicy.isValidMachineId("short"))
    }
}
