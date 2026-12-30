import SwiftUI

/// Tiles, as many beside each other as fit. On its side never one across the fold: both halves then get the same number.
/// It does not scroll by itself: put it in a `ScrollView`.
public struct BBTiles<Data: RandomAccessCollection, Cell: View>: View where Data.Element: Identifiable {
    private let data: Data
    private let minimum: CGFloat
    private let spacing: CGFloat
    private let cell: (Data.Element) -> Cell

    @Environment(\.bbWindow) private var window
    @State private var span = Span()

    /// `minimum`: the least width of a tile. With 160 an upright iPad has four, the unfolded Duo upright three and a phone two.
    public init(_ data: Data, minimum: CGFloat = 160, spacing: CGFloat = 12, @ViewBuilder cell: @escaping (Data.Element) -> Cell) {
        self.data = data
        self.minimum = minimum
        self.spacing = spacing
        self.cell = cell
    }

    public var body: some View {
        LazyVGrid(columns: columns, spacing: spacing) {
            ForEach(data) { cell($0) }
        }
        // As wide as the space, never as wide as the tiles: those beside a fold are fixed, and would keep the width of before a turn.
        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: Span.self) { Span($0.frame(in: .global)) } action: { span = $0 }
    }

    private var columns: [GridItem] {
        guard let fold = span.crossed(by: window.fold) else {
            return [GridItem(.adaptive(minimum: minimum), spacing: spacing)]
        }
        let left = fold.minX - span.minX, right = span.maxX - fold.maxX
        let count = max(1, Int((min(left, right) + spacing) / (minimum + spacing)))
        // The space behind the last tile of the left half is the fold itself.
        return half(left, count, last: fold.width) + half(right, count, last: spacing)
    }

    private func half(_ width: CGFloat, _ count: Int, last: CGFloat) -> [GridItem] {
        let tile = max(0, (width - spacing * CGFloat(count - 1)) / CGFloat(count))
        return (1...count).map { GridItem(.fixed(tile), spacing: $0 == count ? last : spacing) }
    }
}
