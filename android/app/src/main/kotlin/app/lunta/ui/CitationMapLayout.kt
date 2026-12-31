package app.lunta.ui

import kotlin.math.*

/** Plain Kotlin port of apple/Shared/CitationMapLayout.swift. The core's order breaks ties. */
internal data class MapLayoutNode(
    val key: String,
    val seed: Boolean = false,
    val explored: Boolean = false,
    val year: Int? = null,
    val citedBy: UInt = 0u,
    val onlySimilar: Boolean = false,
) {
    val radius = if (seed) 26.0 else (7 + 3.2 * log10(1 + citedBy.toDouble())).coerceIn(7.0, 20.0)
}

internal data class MapLayoutEdge(val from: String, val to: String, val similar: Boolean = false)
internal data class MapPoint(val x: Double = 0.0, val y: Double = 0.0)

internal fun mapYear(date: String): Int? = date.take(4).takeIf { it.length == 4 && it.all { c -> c in '0'..'9' } }?.toIntOrNull()?.takeIf { it > 0 }

internal fun mapLabel(authors: List<String>, year: Int?, title: String): String {
    val first = authors.firstOrNull().orEmpty().trim()
    val words = first.split(' ').filter { it.isNotBlank() }
    val last = words.lastOrNull().orEmpty()
    val name = when {
        ',' in first -> first.substringBefore(',').trim()
        // PubMed initials, e.g. "van der Berg AB".
        words.size > 1 && last.length <= 3 && last.all { it.isUpperCase() } -> words.dropLast(1).joinToString(" ")
        else -> last
    }.ifBlank {
        val titleWords = title.split(' ').filter { it.isNotBlank() }
        titleWords.take(3).joinToString(" ").ifBlank { "Untitled" } + if (titleWords.size > 3) "…" else ""
    }
    return if (year == null) name else "$name $year"
}

/** Both views use the same visible papers and links. Indices below refer to the filtered list. */
internal class CitationMapLayout(all: List<MapLayoutNode>, edges: List<MapLayoutEdge>, showSimilar: Boolean) {
    enum class Relation { Reference, Citing, Similar }
    data class Link(val from: Int, val to: Int, val similar: Boolean)
    data class Neighbor(val index: Int, val relation: Relation)

    val nodes = all.filter { showSimilar || !it.onlySimilar }
    private val indices = nodes.indices.associateBy { nodes[it].key }
    val links = edges.mapNotNull { edge ->
        if (edge.similar && !showSimilar) return@mapNotNull null
        val from = indices[edge.from] ?: return@mapNotNull null
        val to = indices[edge.to] ?: return@mapNotNull null
        if (from == to) null else Link(from, to, edge.similar)
    }
    private val seed = nodes.indexOfFirst { it.seed }.coerceAtLeast(0)
    private val neighbors = Array(nodes.size) { mutableListOf<Neighbor>() }

    init {
        for ((from, to, similar) in links) {
            neighbors[from].add(Neighbor(to, if (similar) Relation.Similar else Relation.Reference))
            neighbors[to].add(Neighbor(from, if (similar) Relation.Similar else Relation.Citing))
        }
    }

    /** Connections of an explored paper in map order, with similar links in either direction. */
    fun groups(index: Int): Map<Relation, List<Int>> = neighbors[index].sortedBy { it.index }
        .groupBy({ it.relation }, { it.index })

    /** Prefer a direct connection to the starting paper for the spoken description. */
    fun connection(index: Int): Neighbor? =
        neighbors[index].firstOrNull { it.index == seed } ?: neighbors[index].firstOrNull()

    data class Tick(val x: Double, val label: String)
    data class Drawing(val points: List<MapPoint>, val ticks: List<Tick> = emptyList())

    /** Equal widths per year. Stagger columns so links between single papers don't all coincide. */
    fun timeline(): Drawing {
        val years = nodes.mapNotNull { it.year }
        val first = years.minOrNull() ?: 0
        val last = years.maxOrNull() ?: 0
        val span = last - first
        val interval = when {
            span <= 8 -> 1
            span <= 16 -> 2
            span <= 40 -> 5
            else -> 10
        }
        val undated = if (years.isEmpty()) 0 else span + interval
        val columns = nodes.indices.groupBy { i -> nodes[i].year?.minus(first) ?: undated }
        val tallest = columns.values.maxOfOrNull { it.size } ?: 1
        val stretch = max(1.0, span / (2.0 * tallest))
        val points = MutableList(nodes.size) { MapPoint() }
        for ((column, indices) in columns) {
            val sorted = indices.sortedWith(compareByDescending<Int> { nodes[it].citedBy }.thenBy { it })
            val shift = (column * 2 % 5 - 2) * 20.0
            sorted.forEachIndexed { row, i ->
                points[i] = MapPoint(column * 80.0, ((row - sorted.lastIndex / 2.0) * 76 + shift) * stretch)
            }
        }
        val ticks = mutableListOf<Tick>()
        if (years.isNotEmpty()) {
            val start = (first + interval - 1) / interval * interval
            for (year in start..last step interval) ticks.add(Tick((year - first) * 80.0, year.toString()))
        }
        if (years.size < nodes.size) ticks.add(Tick(undated * 80.0, "No date"))
        return Drawing(points, ticks)
    }

    private fun initial(): List<MapPoint> {
        val positions = arrayOfNulls<MapPoint>(nodes.size)
        positions[seed] = MapPoint()
        val parents = listOf(seed) + nodes.indices.filter { it != seed && nodes[it].explored }
        val done = BooleanArray(nodes.size)
        // A parent can appear before the paper that connects it to the seed.
        do {
            var progress = false
            for (p in parents) {
                val center = positions[p] ?: continue
                if (done[p]) continue
                done[p] = true
                progress = true
                val kids = neighbors[p].filter { positions[it.index] == null }.distinctBy { it.index }
                    .sortedWith(compareBy({ it.relation }, { nodes[it.index].year ?: Int.MAX_VALUE }, { it.index }))

                fun arc(items: List<Neighbor>, angle: Double, span: Double, radius: Double, reverse: Boolean = false) {
                    val r = max(radius, 44.0 * items.lastIndex / span)
                    items.forEachIndexed { k, child ->
                        val t = if (items.size == 1) 0.5 else k.toDouble() / items.lastIndex
                        val a = if (reverse) angle + span / 2 - span * t else angle - span / 2 + span * t
                        val distance = r + if (k % 2 == 1 && items.size > 6) 22 else 0
                        positions[child.index] = MapPoint(center.x + distance * cos(a), center.y + distance * sin(a))
                    }
                }
                if (p == seed) {
                    arc(kids.filter { it.relation == Relation.Reference }, 0.0, 2.3, 250.0)
                    arc(kids.filter { it.relation == Relation.Citing }, PI, 2.3, 250.0, reverse = true)
                    arc(kids.filter { it.relation == Relation.Similar }, PI / 2, 1.6, 330.0, reverse = true)
                } else {
                    arc(kids, atan2(center.y, center.x), 2.6, 140.0)
                }
            }
        } while (progress)

        // Hiding a similar link can leave an explored cluster disconnected from the seed.
        val rest = positions.indices.filter { positions[it] == null }
        val far = positions.filterNotNull().maxOf { sqrt(it.x * it.x + it.y * it.y) } + 120
        rest.forEachIndexed { k, i ->
            val a = 2 * PI * k / rest.size
            positions[i] = MapPoint(far * cos(a), far * sin(a))
        }
        return positions.map { checkNotNull(it) }
    }

    /** Repel nearby papers, pull linked ones together and tether each to its initial position.
     * Keep the seed fixed and use primitive arrays in the pairwise loop (up to 300 papers). */
    fun layout(): List<MapPoint> {
        if (nodes.isEmpty()) return emptyList()
        val start = initial()
        val n = nodes.size
        val x = DoubleArray(n) { start[it].x }
        val y = DoubleArray(n) { start[it].y }
        val fx = DoubleArray(n)
        val fy = DoubleArray(n)
        val radii = DoubleArray(n) { nodes[it].radius }
        val steps = 120
        repeat(steps) { step ->
            fx.fill(0.0)
            fy.fill(0.0)
            for (i in 0 until n) {
                for (j in i + 1 until n) {
                    var dx = x[i] - x[j]
                    var dy = y[i] - y[j]
                    var squared = dx * dx + dy * dy
                    if (squared > 360_000) continue
                    if (squared < 1e-6) {
                        val angle = (i * 7 + j * 13).toDouble()
                        dx = cos(angle)
                        dy = sin(angle)
                        squared = 1.0
                    }
                    val distance = sqrt(squared)
                    val gap = radii[i] + radii[j] + 16
                    val force = 40_000 / squared + max(0.0, gap - distance) * 0.5
                    val u = dx / distance * force
                    val v = dy / distance * force
                    fx[i] += u
                    fy[i] += v
                    fx[j] -= u
                    fy[j] -= v
                }
            }
            for ((i, j, similar) in links) {
                val dx = x[j] - x[i]
                val dy = y[j] - y[i]
                val distance = max(sqrt(dx * dx + dy * dy), 0.01)
                val force = (distance - if (similar) 170 else 130) * 0.05
                val u = dx / distance * force
                val v = dy / distance * force
                fx[i] += u
                fy[i] += v
                fx[j] -= u
                fy[j] -= v
            }
            val limit = 20 * (1 - step.toDouble() / steps) + 0.5
            for (i in 0 until n) {
                if (i == seed) continue
                val dx = fx[i] + (start[i].x - x[i]) * 0.06
                val dy = fy[i] + (start[i].y - y[i]) * 0.06
                val length = sqrt(dx * dx + dy * dy)
                val scale = if (length > limit) limit / length else 1.0
                x[i] += dx * scale
                y[i] += dy * scale
            }
        }
        return List(n) { MapPoint(x[it], y[it]) }
    }
}
