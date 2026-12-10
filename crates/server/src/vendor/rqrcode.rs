use qrcode::bits::Bits;
use qrcode::canvas::{Canvas, MaskPattern, Module};
use qrcode::{Color, EcLevel, QrCode, Version};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("data too long")]
    DataTooLong,
}

pub fn as_svg(value: &str) -> Result<String, Error> {
    let modules = modules(value)?;
    let count = modules.len();
    let path = path(&modules);
    let dimension = count * 4;
    Ok(format!(
        "<?xml version=\"1.0\" standalone=\"yes\"?><svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:ev=\"http://www.w3.org/2001/xml-events\" width=\"{dimension}\" height=\"{dimension}\" shape-rendering=\"crispEdges\"><path d=\"{path}\" fill=\"#000\" transform=\"translate(0,0) scale(4)\"/></svg>"
    ))
}

pub fn modules(value: &str) -> Result<Vec<Vec<bool>>, Error> {
    let (version, code) = (1..=40)
        .find_map(|number| {
            let version = Version::Normal(number);
            let mut bits = Bits::new(version);
            bits.push_byte_data(value.as_bytes()).ok()?;
            bits.push_terminator(EcLevel::H).ok()?;
            QrCode::with_bits(bits, EcLevel::H)
                .ok()
                .map(|code| (version, code))
        })
        .ok_or(Error::DataTooLong)?;
    let width = code.width();
    let source: Vec<bool> = code
        .to_colors()
        .into_iter()
        .map(|color| color == Color::Dark)
        .collect();
    let mut base = Canvas::new(version, EcLevel::H);
    base.draw_all_functional_patterns();
    let templates: Vec<Vec<bool>> = patterns()
        .iter()
        .map(|pattern| {
            let mut canvas = base.clone();
            canvas.apply_mask(*pattern);
            canvas
                .into_colors()
                .into_iter()
                .map(|color| color == Color::Dark)
                .collect()
        })
        .collect();
    let source_mask = (0..8)
        .min_by_key(|pattern| {
            (0..width * width)
                .filter(|index| {
                    base.get((index % width) as i16, (index / width) as i16) != Module::Empty
                        && source[*index] != templates[*pattern][*index]
                })
                .count()
        })
        .expect("mask patterns are non-empty");
    let candidates: Vec<Vec<bool>> = (0..8)
        .map(|pattern| {
            let mut candidate = templates[pattern].clone();
            for y in 0..width {
                for x in 0..width {
                    if base.get(x as i16, y as i16) == Module::Empty {
                        let index = y * width + x;
                        candidate[index] = source[index]
                            ^ mask_applies(source_mask, x, y)
                            ^ mask_applies(pattern, x, y);
                    }
                }
            }
            candidate
        })
        .collect();
    let best = (0..8)
        .min_by(|left, right| {
            legacy_score(&candidates[*left], width)
                .partial_cmp(&legacy_score(&candidates[*right], width))
                .expect("finite QR score")
        })
        .expect("mask patterns are non-empty");
    Ok(candidates[best]
        .chunks(width)
        .map(|row| row.to_vec())
        .collect())
}

fn patterns() -> [MaskPattern; 8] {
    [
        MaskPattern::Checkerboard,
        MaskPattern::HorizontalLines,
        MaskPattern::VerticalLines,
        MaskPattern::DiagonalLines,
        MaskPattern::LargeCheckerboard,
        MaskPattern::Fields,
        MaskPattern::Diamonds,
        MaskPattern::Meadow,
    ]
}

fn mask_applies(pattern: usize, x: usize, y: usize) -> bool {
    match pattern {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (y / 2 + x / 3).is_multiple_of(2),
        5 => (x * y) % 2 + (x * y) % 3 == 0,
        6 => ((x * y) % 2 + (x * y) % 3).is_multiple_of(2),
        _ => ((x * y) % 3 + (x + y) % 2).is_multiple_of(2),
    }
}

fn legacy_score(modules: &[bool], width: usize) -> f64 {
    let mut score = 0;
    for y in 0..width {
        for x in 0..width {
            let dark = modules[y * width + x];
            let mut same = 0;
            for dy in -1_isize..=1 {
                for dx in -1_isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let adjacent_x = x as isize + dx;
                    let adjacent_y = y as isize + dy;
                    if adjacent_x >= 0
                        && adjacent_y >= 0
                        && adjacent_x < width as isize
                        && adjacent_y < width as isize
                        && modules[adjacent_y as usize * width + adjacent_x as usize] == dark
                    {
                        same += 1;
                    }
                }
            }
            if same > 5 {
                score += 3 + same - 5;
            }
        }
    }
    for y in 0..width - 1 {
        for x in 0..width - 1 {
            let color = modules[y * width + x];
            if modules[y * width + x + 1] == color
                && modules[(y + 1) * width + x] == color
                && modules[(y + 1) * width + x + 1] == color
            {
                score += 3;
            }
        }
    }
    for y in 0..width {
        for x in 0..width - 6 {
            if dangerous((0..7).map(|offset| modules[y * width + x + offset])) {
                score += 40;
            }
        }
    }
    for x in 0..width {
        for y in 0..width - 6 {
            if dangerous((0..7).map(|offset| modules[(y + offset) * width + x])) {
                score += 40;
            }
        }
    }
    let dark = modules.iter().filter(|value| **value).count();
    f64::from(score) + ((100.0 * dark as f64 / modules.len() as f64 - 50.0).abs() / 5.0 * 10.0)
}

fn dangerous(values: impl Iterator<Item = bool>) -> bool {
    values.eq([true, false, true, true, true, false, true])
}

fn path(modules: &[Vec<bool>]) -> String {
    let count = modules.len();
    let size = count + 1;
    let mut edges = vec![vec![Vec::<(usize, usize, usize)>::new(); size]; size];
    let mut edge_count = 0;
    let dark = |row: usize, column: usize| {
        modules
            .get(row)
            .and_then(|line| line.get(column))
            .is_some_and(|value| *value)
    };
    for row in 0..=count {
        for column in 0..count {
            let above = dark(row.wrapping_sub(1), column);
            let below = dark(row, column);
            let edge = if above && !below {
                Some((column + 1, row, 2))
            } else if !above && below {
                Some((column, row, 3))
            } else {
                None
            };
            if let Some((x, y, direction)) = edge {
                edges[y][x].push((x, y, direction));
                edge_count += 1;
            }
        }
    }
    for row in 0..count {
        for column in 0..=count {
            let left = dark(row, column.wrapping_sub(1));
            let right = dark(row, column);
            let edge = if left && !right {
                Some((column, row, 1))
            } else if !left && right {
                Some((column, row + 1, 0))
            } else {
                None
            };
            if let Some((x, y, direction)) = edge {
                edges[y][x].push((x, y, direction));
                edge_count += 1;
            }
        }
    }
    let mut parts = String::new();
    let mut search_y = 0;
    let mut search_x = 0;
    while edge_count > 0 {
        let mut start = None;
        for (y, row) in edges.iter().enumerate().skip(search_y) {
            let first_x = if y == search_y { search_x } else { 0 };
            for (x, cell) in row.iter().enumerate().skip(first_x) {
                if let Some(edge) = cell.first() {
                    start = Some((*edge, x, y));
                    break;
                }
            }
            if start.is_some() {
                break;
            }
        }
        let (mut current, found_x, found_y) = start.expect("remaining edge is reachable");
        search_x = found_x;
        search_y = found_y;
        parts.push('M');
        parts.push_str(&current.0.to_string());
        parts.push(' ');
        parts.push_str(&current.1.to_string());
        let mut current_direction = None;
        let mut current_count = 0;
        loop {
            let (x, y, direction) = current;
            let index = edges[y][x]
                .iter()
                .position(|edge| *edge == current)
                .expect("current edge remains present");
            edges[y][x].remove(index);
            edge_count -= 1;
            if current_direction == Some(direction) {
                current_count += 1;
            } else {
                if let Some(previous) = current_direction {
                    push_direction(&mut parts, previous, current_count);
                }
                current_direction = Some(direction);
                current_count = 1;
            }
            let (next_x, next_y) = match direction {
                0 => (x, y - 1),
                1 => (x, y + 1),
                2 => (x - 1, y),
                _ => (x + 1, y),
            };
            let Some(next) = edges[next_y][next_x].first() else {
                break;
            };
            current = *next;
        }
        parts.push('z');
    }
    parts
}

fn push_direction(path: &mut String, direction: usize, count: usize) {
    path.push_str(match direction {
        0 => "v-",
        1 => "v",
        2 => "h-",
        _ => "h",
    });
    path.push_str(&count.to_string());
}
