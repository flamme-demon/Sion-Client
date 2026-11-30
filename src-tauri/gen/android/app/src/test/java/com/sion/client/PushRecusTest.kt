package com.sion.client

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PushRecusTest {
    @Test
    fun unMpOuPokeNestPasPerduAvantLaSynchroDesSalons() {
        for (mode in listOf("all", "mentions", "minimal")) {
            assertTrue("Sans métadonnées : $mode", PushRecus.doitNotifier(mode, null))
            assertTrue("MP connu : $mode", PushRecus.doitNotifier(mode, "true"))
        }
    }

    @Test
    fun lesSalonsNonPrivesConnusRestentFiltres() {
        assertFalse(PushRecus.doitNotifier("mentions", "false"))
        assertFalse(PushRecus.doitNotifier("minimal", "false"))
        assertTrue(PushRecus.doitNotifier("all", "false"))
    }
}
