use geo::{Coord, Geometry, GeometryCollection, LineString, MultiLineString, MultiPoint, MultiPolygon, Point, Polygon};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use savvy::{ListSexp, Result as SavvyResult, Sexp, TypedSexp, savvy_err};

/// Coordinates of an `n x d` sf matrix (column-major: x is the first `n` values, y the next `n`).
struct Coords<'a> {
    data: &'a [f64],
    n: usize,
}

/// Store the raw geometries in a temporary enum
enum RawGeom<'a> {
    Point(&'a [f64]),
    MultiPoint(Coords<'a>),
    LineString(Coords<'a>),
    Polygon(Vec<Coords<'a>>),
    MultiLineString(Vec<Coords<'a>>),
    MultiPolygon(Vec<Vec<Coords<'a>>>),
    Collection(Vec<RawGeom<'a>>),
}

/// Parse geometries from `sfc`, in parallel.
pub(crate) fn parse_geometry(sfc: ListSexp) -> SavvyResult<Vec<Geometry<f64>>> {
    if sfc.is_empty() {
        return Err(savvy_err!("Geometry list is empty."));
    }

    // for an homogeneous sfc class we can take the geometry type it gives us instead of computing it per geometry
    let kind = sfc
        .get_class()
        .and_then(|c| c.first().copied())
        .and_then(|c| c.strip_prefix("sfc_"))
        .filter(|&k| k != "GEOMETRY"); // a "GEOMETRY" is an heterogeneous geometry class

    let raw = sfc
        .values_iter()
        .map(|s| read_sfg(s, kind))
        .collect::<SavvyResult<Vec<_>>>()?;
    Ok(raw.par_iter().map(RawGeom::to_geo).collect())
}

/// Read a `sfg` object from `sf`
fn read_sfg<'a>(sexp: Sexp, kind: Option<&'static str>) -> SavvyResult<RawGeom<'a>> {
    let kind = match kind {
        Some(k) => k,
        None => {
            let class = sexp.get_class().ok_or(savvy_err!("Geometry without an sf class."))?;
            *class.get(1).ok_or(savvy_err!("Unexpected sf class: {class:?}"))?
        }
    };

    let sfg = match kind {
        "POINT" => RawGeom::Point(real(sexp)?),
        "MULTIPOINT" => RawGeom::MultiPoint(matrix(sexp)?),
        "LINESTRING" => RawGeom::LineString(matrix(sexp)?),
        "MULTILINESTRING" => RawGeom::MultiLineString(matrices(sexp)?),
        "POLYGON" => RawGeom::Polygon(matrices(sexp)?),
        "MULTIPOLYGON" => RawGeom::MultiPolygon(list(sexp)?.values_iter().map(matrices).collect::<SavvyResult<_>>()?),
        "GEOMETRYCOLLECTION" => RawGeom::Collection(
            list(sexp)?
                .values_iter()
                .map(|s| read_sfg(s, None))
                .collect::<SavvyResult<_>>()?,
        ),
        other => return Err(savvy_err!("Unsupported geometry type: {other}")),
    };

    Ok(sfg)
}

/// Borrow the data of an R numeric vector
fn real<'a>(sexp: Sexp) -> SavvyResult<&'a [f64]> {
    match sexp.into_typed() {
        TypedSexp::Real(r) => {
            let s = r.as_slice();
            /* SAFETY: the vector belongs to the sfc that R passed in. R keeps it protected and unmodified for
            the whole call, and nothing allocates on the R heap while the slices are in use, so the data
            pointer stays valid for the caller's `'a` even after this `RealSexp` wrapper is dropped. */
            Ok(unsafe { std::slice::from_raw_parts(s.as_ptr(), s.len()) })
        }
        _ => Err(savvy_err!("Coordinates must be numeric.")),
    }
}

/// Some geometries are passed as matrices, so we parse out the individual coordinates
fn matrix<'a>(sexp: Sexp) -> SavvyResult<Coords<'a>> {
    let (n, d) = match sexp.get_dim() {
        Some(&[n, d]) if d >= 2 => (n as usize, d as usize),
        _ => return Err(savvy_err!("Expected a coordinate matrix of at least 2 dimensions.")),
    };

    let data = real(sexp)?;
    if data.len() != n * d {
        return Err(savvy_err!("Coordinate matrix has an unexpected length."));
    }

    Ok(Coords { data, n })
}

// Some even other geometries are passed as a list
fn list(sexp: Sexp) -> SavvyResult<ListSexp> {
    match sexp.into_typed() {
        TypedSexp::List(l) => Ok(l),
        _ => Err(savvy_err!("Expected a list of coordinate matrices.")),
    }
}

/// Some other geometries are passed as a list of matrices
fn matrices<'a>(sexp: Sexp) -> SavvyResult<Vec<Coords<'a>>> {
    list(sexp)?.values_iter().map(matrix).collect()
}

impl Coords<'_> {
    fn coords(&self) -> impl Iterator<Item = Coord<f64>> + '_ {
        let (x, y) = (&self.data[..self.n], &self.data[self.n..2 * self.n]);
        x.iter().zip(y).map(|(&x, &y)| Coord { x, y })
    }

    fn line(&self) -> LineString<f64> {
        self.coords().collect()
    }
}

/// Reconstruct a polygon from a slice of `Coords`
fn polygon(rings: &[Coords]) -> Polygon<f64> {
    let mut rings = rings.iter().map(Coords::line);
    let exterior = rings.next().unwrap_or_else(|| LineString::new(vec![]));
    Polygon::new(exterior, rings.collect())
}

impl RawGeom<'_> {
    fn to_geo(&self) -> Geometry<f64> {
        match self {
            // an empty POINT is c(NA, NA): burn nothing
            RawGeom::Point(v) if v.len() < 2 || v[0].is_nan() || v[1].is_nan() => {
                Geometry::GeometryCollection(GeometryCollection::empty())
            }
            RawGeom::Point(v) => Point::new(v[0], v[1]).into(),
            RawGeom::MultiPoint(c) => c.coords().map(Point::from).collect::<MultiPoint<f64>>().into(),
            RawGeom::LineString(c) => c.line().into(),
            RawGeom::Polygon(rings) => polygon(rings).into(),
            RawGeom::MultiLineString(lines) => MultiLineString::new(lines.iter().map(Coords::line).collect()).into(),
            RawGeom::MultiPolygon(polys) => MultiPolygon::new(polys.iter().map(|p| polygon(p)).collect()).into(),
            RawGeom::Collection(geoms) => Geometry::GeometryCollection(GeometryCollection::new_from(
                geoms.iter().map(RawGeom::to_geo).collect(),
            )),
        }
    }
}
