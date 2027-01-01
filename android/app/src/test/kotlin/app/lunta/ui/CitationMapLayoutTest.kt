package app.lunta.ui

import app.lunta.ui.CitationMapLayout.Relation
import org.junit.Assert.*
import org.junit.Test
import kotlin.math.hypot

class CitationMapLayoutTest {
    private val papers = listOf(
        MapLayoutNode("seed", seed = true, explored = true),
        MapLayoutNode("recent", year = 2017, citedBy = 50u),
        MapLayoutNode("early", year = 1990),
        MapLayoutNode("citing", explored = true),
        MapLayoutNode("related", onlySimilar = true),
        MapLayoutNode("next"),
    )
    private val edges = listOf(
        MapLayoutEdge("seed", "recent"),
        MapLayoutEdge("seed", "early"),
        MapLayoutEdge("citing", "seed"),
        MapLayoutEdge("related", "seed", similar = true),
        MapLayoutEdge("next", "citing"),
        MapLayoutEdge("recent", "citing", similar = true),
    )

    @Test fun sameMapSamePositionsWithTheSeedFixed() {
        for (similar in listOf(false, true)) {
            val graph = CitationMapLayout(papers, edges, similar)
            val points = graph.layout()
            assertEquals(points, CitationMapLayout(papers, edges, similar).layout())
            assertTrue(points.all { it.x.isFinite() && it.y.isFinite() })
            val at = graph.nodes.map { it.key }.zip(points).toMap()
            assertEquals(MapPoint(), at.getValue("seed"))
            val early = at.getValue("early")
            val recent = at.getValue("recent")
            assertTrue(early.x > 0 && recent.x > 0 && early.y < recent.y)
            val citing = at.getValue("citing")
            assertTrue(citing.x < 0)
            if (similar) assertTrue(at.getValue("related").y > 0)
            val next = at.getValue("next")
            assertTrue(hypot(next.x - citing.x, next.y - citing.y) < hypot(next.x, next.y))
        }
    }

    @Test fun keyLabelsAndTidyColumns() {
        val many = listOf(MapLayoutNode("seed", seed = true, explored = true)) +
            (0 until 30).map { MapLayoutNode("r$it", year = 1990 + it, citedBy = (it * 10).toUInt(), explored = it == 2) } +
            (0 until 6).map { MapLayoutNode("x$it", year = 1980 + it) }
        val links = (0 until 30).map { MapLayoutEdge("seed", "r$it") } + (0 until 6).map { MapLayoutEdge("r2", "x$it") }
        val keyed = keyLabels(many, count = 2)
        assertEquals(setOf("seed", "r2", "r29", "r28"), keyed)
        val graph = CitationMapLayout(many, links, false)
        val at = graph.nodes.map { it.key }.zip(graph.layout()).toMap()
        val refs = (0 until 30).map { at.getValue("r$it") }
        assertTrue(refs.all { it.x > 150 })
        assertTrue(refs.map { Math.round(it.x / 55) }.toSet().size <= 4)
        assertTrue(refs.first().y < refs.last().y)
        assertTrue((0 until 6).all { at.getValue("x$it").x > refs.maxOf { r -> r.x } - 20 })
    }

    @Test fun hidingSimilarDropsOnlySimilarPapersAndAllSimilarLinks() {
        val off = CitationMapLayout(papers, edges, false)
        assertEquals(listOf("seed", "recent", "early", "citing", "next"), off.nodes.map { it.key })
        assertEquals(4, off.links.size)
        assertFalse(off.links.any { it.similar })
        assertEquals(listOf(1, 2), off.groups(0)[Relation.Reference])
        assertEquals(listOf(3), off.groups(0)[Relation.Citing])
        assertEquals(listOf(4), off.groups(3)[Relation.Citing])
        assertNull(off.groups(3)[Relation.Similar])

        val on = CitationMapLayout(papers, edges, true)
        assertEquals(papers, on.nodes)
        assertEquals(edges.size, on.links.size)
        assertEquals(listOf(4), on.groups(0)[Relation.Similar])
        assertEquals(listOf(0), on.groups(4)[Relation.Similar])
        assertEquals(listOf(1), on.groups(3)[Relation.Similar])
    }

    @Test fun timelineUsesYearColumnsThenCitationCountAndMapOrder() {
        val all = papers + listOf(MapLayoutNode("tie", year = 2017, citedBy = 50u), MapLayoutNode("top", year = 2017, citedBy = 99u))
        val graph = CitationMapLayout(all, edges, false)
        val drawing = graph.timeline()
        assertEquals(drawing, graph.timeline())
        val at = graph.nodes.map { it.key }.zip(drawing.points).toMap()
        assertFalse(at.containsKey("related"))
        assertEquals(27 * 80.0, at.getValue("recent").x - at.getValue("early").x, 0.0)
        assertEquals(at.getValue("recent").x, at.getValue("top").x, 0.0)
        assertTrue(at.getValue("top").y + 60 < at.getValue("recent").y)
        assertTrue(at.getValue("recent").y + 60 < at.getValue("tie").y)
        assertTrue(at.getValue("seed").x > at.getValue("recent").x)
        assertEquals(listOf("1990", "1995", "2000", "2005", "2010", "2015", "No date"), drawing.ticks.map { it.label })
        val undated = CitationMapLayout(listOf(papers.first()), emptyList(), false).timeline()
        assertEquals("No date", undated.ticks.single().label)
        for ((span, step) in listOf(8 to 1, 9 to 2, 17 to 5, 41 to 10)) {
            val pair = listOf(MapLayoutNode("a", year = 2000), MapLayoutNode("b", year = 2000 + span))
            assertEquals((2000 + step).toString(), CitationMapLayout(pair, emptyList(), false).timeline().ticks[1].label)
        }
    }

    @Test fun labelsAndCircleSizes() {
        val year = mapYear("2019-04-02")
        for (author in listOf("Sarah Jäkel", "Jäkel, Sarah", "Jäkel S")) {
            assertEquals("Jäkel 2019", mapLabel(listOf(author), year, ""))
        }
        assertEquals("One two three…", mapLabel(emptyList(), mapYear(""), "One two three four"))
        assertEquals(6.0, MapLayoutNode("uncited").radius, 0.0)
        assertEquals(15.0, MapLayoutNode("many", citedBy = UInt.MAX_VALUE).radius, 0.0)
        assertTrue(MapLayoutNode("some", citedBy = 10u).radius < MapLayoutNode("more", citedBy = 100u).radius)
        assertTrue(papers.first().radius > 15.0)
    }

    @Test fun anExploredClusterSurvivesHidingItsSimilarLinkToTheSeed() {
        val graph = CitationMapLayout(
            listOf(papers.first(), MapLayoutNode("other", explored = true), MapLayoutNode("ref")),
            listOf(MapLayoutEdge("seed", "other", similar = true), MapLayoutEdge("other", "ref")),
            showSimilar = false,
        )
        assertTrue(graph.groups(0).isEmpty())
        assertEquals(listOf(2), graph.groups(1)[Relation.Reference])
        val positions = graph.layout()
        assertEquals(3, positions.distinct().size)
        assertEquals(positions, graph.layout())
    }
}
