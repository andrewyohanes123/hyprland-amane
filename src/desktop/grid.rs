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
    ]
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
/// resized) and off each other, to the first free cell in reading order.
pub fn resolve(tiles: &mut [TileConfig], fixed: usize, columns: u32, rows: u32) {
    let columns = columns.max(1);
    let rows = rows.max(1);

    // the fixed tile itself stays inside the grid
    if let Some(tile) = tiles.get_mut(fixed) {
        let (width, height) = tile.size.cells();
        tile.column = tile.column.min(columns.saturating_sub(width));
        tile.row = tile.row.min(rows.saturating_sub(height));
    }

    let order: Vec<usize> = std::iter::once(fixed).chain((0..tiles.len()).filter(|index| *index != fixed)).collect();
    let mut placed: Vec<usize> = Vec::new();

    for index in order {
        if index >= tiles.len() {
            continue;
        }
        let clear = |tile: &TileConfig, placed: &[usize], tiles: &[TileConfig]| {
            fits(tile, columns, rows) && placed.iter().all(|other| !overlaps(tile, &tiles[*other]))
        };
        if !clear(&tiles[index], &placed, tiles) {
            let mut candidate = tiles[index];
            let mut found = false;
            'search: for row in 0..rows {
                for column in 0..columns {
                    candidate.column = column;
                    candidate.row = row;
                    if clear(&candidate, &placed, tiles) {
                        found = true;
                        break 'search;
                    }
                }
            }
            // a full grid leaves the tile where it was rather than losing it
            if found {
                tiles[index] = candidate;
            }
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
    fn keeps_tiles_on_screen() {
        let mut tiles = vec![TileConfig { kind: TileKind::Cpu, size: TileSize::Large, column: 30, row: 30 }];
        resolve(&mut tiles, 0, 10, 8);
        assert_eq!((tiles[0].column, tiles[0].row), (6, 4));
    }
}
