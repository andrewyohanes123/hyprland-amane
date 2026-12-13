//! Metro-style tile placement: tiles sit on a grid of square cells, never overlap,
//! and a tile that grows or moves pushes the ones it lands on to the next free spot.

use crate::settings::{TileConfig, TileKind, TileSize};

pub const CELL: f32 = 76.0;
pub const GAP: f32 = 8.0;
pub const ORIGIN: f32 = 24.0;

/// Pixel position of a grid cell's top-left corner.
pub fn position(column: u32, row: u32) -> (f32, f32) {
    (ORIGIN + column as f32 * (CELL + GAP), ORIGIN + row as f32 * (CELL + GAP))
}

/// Pixel size of a tile.
pub fn size(size: TileSize) -> (f32, f32) {
    let (columns, rows) = size.cells();
    (columns as f32 * CELL + (columns - 1) as f32 * GAP, rows as f32 * CELL + (rows - 1) as f32 * GAP)
}

/// The nearest cell to a pixel position.
pub fn snap(x: f32, y: f32) -> (u32, u32) {
    let step = CELL + GAP;
    (((x - ORIGIN) / step).round().max(0.0) as u32, ((y - ORIGIN) / step).round().max(0.0) as u32)
}

/// How many cells fit in a window of this size.
pub fn capacity(width: f32, height: f32) -> (u32, u32) {
    let step = CELL + GAP;
    (((width - ORIGIN * 2.0 + GAP) / step).floor().max(1.0) as u32, ((height - ORIGIN * 2.0 + GAP) / step).floor().max(1.0) as u32)
}

pub fn defaults() -> Vec<TileConfig> {
    vec![
        TileConfig { kind: TileKind::Cpu, size: TileSize::Medium, column: 0, row: 0 },
        TileConfig { kind: TileKind::Memory, size: TileSize::Medium, column: 2, row: 0 },
        TileConfig { kind: TileKind::Disk, size: TileSize::Medium, column: 0, row: 2 },
        TileConfig { kind: TileKind::DiskIo, size: TileSize::Medium, column: 2, row: 2 },
        TileConfig { kind: TileKind::Network, size: TileSize::Medium, column: 0, row: 4 },
        TileConfig { kind: TileKind::NowPlaying, size: TileSize::Medium, column: 2, row: 4 },
    ]
}

/// The first cell, in reading order, where a tile of this size fits without
/// covering another; `None` when the grid is full.
pub fn first_free(tiles: &[TileConfig], size: TileSize, columns: u32, rows: u32) -> Option<(u32, u32)> {
    let mut candidate = TileConfig { kind: TileKind::Cpu, size, column: 0, row: 0 };
    for row in 0..rows {
        for column in 0..columns {
            candidate.column = column;
            candidate.row = row;
            if fits(&candidate, columns, rows) && tiles.iter().all(|tile| !overlaps(&candidate, tile)) {
                return Some((column, row));
            }
        }
    }
    None
}

fn overlaps(a: &TileConfig, b: &TileConfig) -> bool {
    let (aw, ah) = a.size.cells();
    let (bw, bh) = b.size.cells();
    a.column < b.column + bw && b.column < a.column + aw && a.row < b.row + bh && b.row < a.row + ah
}

fn fits(tile: &TileConfig, columns: u32, rows: u32) -> bool {
    let (width, height) = tile.size.cells();
    tile.column + width <= columns && tile.row + height <= rows
}

/// Keeps every tile inside the grid and moves tiles off `fixed` (the one just moved or
/// resized). Tiles it doesn't land on never move; each tile it does land on goes to the
/// free cell nearest to where it was, biggest first, so nothing is pushed onto a third
/// tile and the layout doesn't reshuffle as a tile is dragged across it.
pub fn resolve(tiles: &mut [TileConfig], fixed: usize, columns: u32, rows: u32) {
    let columns = columns.max(1);
    let rows = rows.max(1);

    // the fixed tile itself stays inside the grid
    if let Some(tile) = tiles.get_mut(fixed) {
        let (width, height) = tile.size.cells();
        tile.column = tile.column.min(columns.saturating_sub(width));
        tile.row = tile.row.min(rows.saturating_sub(height));
    }

    let mut placed: Vec<usize> = Vec::new();
    if fixed < tiles.len() {
        placed.push(fixed);
    }

    // every tile that can stay where it is does, earlier tiles winning old overlaps
    let mut displaced: Vec<usize> = Vec::new();
    for index in (0..tiles.len()).filter(|index| *index != fixed) {
        let clear = fits(&tiles[index], columns, rows) && placed.iter().all(|other| !overlaps(&tiles[index], &tiles[*other]));
        if clear {
            placed.push(index);
        } else {
            displaced.push(index);
        }
    }

    // big tiles are the hardest to fit, so they choose first; the sort keeps layout
    // order among tiles of one size
    displaced.sort_by_key(|index| {
        let (width, height) = tiles[*index].size.cells();
        std::cmp::Reverse(width * height)
    });

    for index in displaced {
        let original = tiles[index];
        let mut nearest: Option<(u64, TileConfig)> = None;
        for row in 0..rows {
            for column in 0..columns {
                let candidate = TileConfig { column, row, ..original };
                if !fits(&candidate, columns, rows) || placed.iter().any(|other| overlaps(&candidate, &tiles[*other])) {
                    continue;
                }
                let dx = i64::from(column) - i64::from(original.column);
                let dy = i64::from(row) - i64::from(original.row);
                let distance = (dx * dx + dy * dy) as u64;
                // ties go to the first cell in reading order
                if nearest.is_none_or(|(best, _)| distance < best) {
                    nearest = Some((distance, candidate));
                }
            }
        }
        // a full grid leaves the tile where it was rather than losing it
        if let Some((_, tile)) = nearest {
            tiles[index] = tile;
        }
        placed.push(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_metro() {
        assert_eq!(size(TileSize::Small), (76.0, 76.0));
        assert_eq!(size(TileSize::Medium), (160.0, 160.0));
        assert_eq!(size(TileSize::Wide), (328.0, 160.0));
        assert_eq!(size(TileSize::Large), (328.0, 328.0));
    }

    #[test]
    fn snaps_to_nearest_cell() {
        let (x, y) = position(3, 2);
        assert_eq!(snap(x + 20.0, y - 20.0), (3, 2));
        assert_eq!(snap(-50.0, -50.0), (0, 0));
    }

    #[test]
    fn growing_a_tile_pushes_its_neighbour() {
        let mut tiles = defaults();
        // CPU grows to wide and now covers Memory's cells
        tiles[0].size = TileSize::Wide;
        resolve(&mut tiles, 0, 20, 10);
        for (index, a) in tiles.iter().enumerate() {
            for b in tiles.iter().skip(index + 1) {
                assert!(!overlaps(a, b), "{a:?} overlaps {b:?}");
            }
        }
        assert_eq!((tiles[0].column, tiles[0].row), (0, 0));
    }

    #[test]
    fn finds_the_first_free_cell() {
        let tiles = defaults();
        // the defaults fill a 4 by 6 block; a medium tile goes to its right
        assert_eq!(first_free(&tiles, TileSize::Medium, 10, 10), Some((4, 0)));
        // in a 4 column grid it goes below
        assert_eq!(first_free(&tiles, TileSize::Medium, 4, 10), Some((0, 6)));
        assert_eq!(first_free(&tiles, TileSize::Large, 4, 8), None);
        assert_eq!(first_free(&[], TileSize::Small, 1, 1), Some((0, 0)));
    }

    #[test]
    fn defaults_do_not_overlap() {
        let tiles = defaults();
        for (index, a) in tiles.iter().enumerate() {
            for b in tiles.iter().skip(index + 1) {
                assert!(!overlaps(a, b), "{a:?} overlaps {b:?}");
            }
        }
    }

    fn no_overlaps(tiles: &[TileConfig]) {
        for (index, a) in tiles.iter().enumerate() {
            for b in tiles.iter().skip(index + 1) {
                assert!(!overlaps(a, b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn only_the_tile_landed_on_moves_and_not_far() {
        let before = defaults();
        let mut tiles = before.clone();
        // Network (0,4) dragged onto CPU (0,0)
        tiles[4].column = 0;
        tiles[4].row = 0;
        resolve(&mut tiles, 4, 12, 10);
        no_overlaps(&tiles);
        assert_eq!((tiles[4].column, tiles[4].row), (0, 0));
        // everything else stays put
        for index in [1, 2, 3, 5] {
            assert_eq!(tiles[index], before[index], "{:?} moved", tiles[index].kind);
        }
        // CPU steps aside by two cells, not to some far corner
        assert_eq!((tiles[0].column, tiles[0].row), (4, 0));
    }

    #[test]
    fn a_pushed_tile_never_lands_on_a_third_one() {
        // a row of medium tiles with no room to their left
        let mut tiles: Vec<TileConfig> = (0..4).map(|index| TileConfig { kind: TileKind::Cpu, size: TileSize::Medium, column: index * 2, row: 0 }).collect();
        let before = tiles.clone();
        // the last one dropped onto the first
        tiles[3].column = 0;
        resolve(&mut tiles, 3, 8, 6);
        no_overlaps(&tiles);
        // the middle two never move
        assert_eq!(tiles[1], before[1]);
        assert_eq!(tiles[2], before[2]);
        // the first takes the nearest free spot: just below where it was
        assert_eq!((tiles[0].column, tiles[0].row), (0, 2));
    }

    #[test]
    fn keeps_tiles_on_screen() {
        let mut tiles = vec![TileConfig { kind: TileKind::Cpu, size: TileSize::Large, column: 30, row: 30 }];
        resolve(&mut tiles, 0, 10, 8);
        assert_eq!((tiles[0].column, tiles[0].row), (6, 4));
    }
}
