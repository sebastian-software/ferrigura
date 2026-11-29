// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/nodeshape/shape.go.

use crate::NodeGeometry;

use super::PortShape;

/// Identity of an upstream D2 shape independent of the renderer's spelling.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum D2ShapeKind {
    Square,
    RealSquare,
    Parallelogram,
    Document,
    Cylinder,
    Queue,
    Page,
    Package,
    Step,
    Callout,
    StoredData,
    Person,
    C4Person,
    Diamond,
    Oval,
    Circle,
    Hexagon,
    Cloud,
    Table,
    Class,
    Text,
    Code,
    Image,
}

const KINDS: [(D2ShapeKind, &str); 23] = {
    use D2ShapeKind::*;
    [
        (Square, "Square"),
        (RealSquare, "RealSquare"),
        (Parallelogram, "Parallelogram"),
        (Document, "Document"),
        (Cylinder, "Cylinder"),
        (Queue, "Queue"),
        (Page, "Page"),
        (Package, "Package"),
        (Step, "Step"),
        (Callout, "Callout"),
        (StoredData, "StoredData"),
        (Person, "Person"),
        (C4Person, "C4Person"),
        (Diamond, "Diamond"),
        (Oval, "Oval"),
        (Circle, "Circle"),
        (Hexagon, "Hexagon"),
        (Cloud, "Cloud"),
        (Table, "Table"),
        (Class, "Class"),
        (Text, "Text"),
        (Code, "Code"),
        (Image, "Image"),
    ]
};

impl D2ShapeKind {
    pub(crate) const fn is_rectangular(self) -> bool {
        matches!(
            self,
            Self::Square
                | Self::RealSquare
                | Self::Table
                | Self::Class
                | Self::Text
                | Self::Code
                | Self::Image
        )
    }

    /// Horizontal and upward offsets of the extra rendered shape.
    pub(crate) const fn source_modifier_extent(self, is_3d: bool, is_multiple: bool) -> [f64; 2] {
        if is_3d {
            [
                15.0,
                if matches!(self, Self::Hexagon) {
                    7.0
                } else {
                    15.0
                },
            ]
        } else if is_multiple {
            [10.0; 2]
        } else {
            [0.0; 2]
        }
    }

    pub(crate) const fn aspect_ratio_one(self) -> bool {
        matches!(self, Self::RealSquare | Self::Circle)
    }

    pub(crate) fn from_dsl_name(name: &str) -> Option<Self> {
        match name {
            "" | "rectangle" | "sequence_diagram" | "hierarchy" => Some(Self::Square),
            "square" => Some(Self::RealSquare),
            "stored_data" => Some(Self::StoredData),
            "c4-person" => Some(Self::C4Person),
            "sql_table" => Some(Self::Table),
            _ => KINDS.iter().find_map(|&(kind, type_name)| {
                (!matches!(
                    kind,
                    Self::RealSquare | Self::StoredData | Self::C4Person | Self::Table
                ) && type_name.eq_ignore_ascii_case(name))
                .then_some(kind)
            }),
        }
    }

    #[must_use]
    pub fn from_type_name(name: &str) -> Option<Self> {
        if name.is_empty() {
            return Some(Self::Square);
        }
        KINDS
            .iter()
            .find_map(|&(kind, known)| (known == name).then_some(kind))
    }

    #[must_use]
    pub fn type_name(self) -> &'static str {
        Self::type_name_for_tag(self as u8)
    }

    /// Resolves the serialized shape-kind ordinal. Unknown ordinals have no name.
    #[must_use]
    pub fn type_name_for_tag(tag: u8) -> &'static str {
        KINDS.get(usize::from(tag)).map_or("", |&(_, name)| name)
    }
}

/// A D2 shape identity bound to the caller's positioned body.
#[derive(Debug)]
pub struct PositionedD2Shape<'a> {
    pub kind: D2ShapeKind,
    pub declared_type: &'a str,
    pub body: &'a NodeGeometry,
    ports: Option<PortShape>,
}

impl<'a> PositionedD2Shape<'a> {
    #[must_use]
    pub fn new(declared_type: &'a str, body: &'a NodeGeometry) -> Option<Self> {
        let kind = D2ShapeKind::from_type_name(declared_type)?;
        let ports = match kind {
            D2ShapeKind::Square
            | D2ShapeKind::RealSquare
            | D2ShapeKind::Class
            | D2ShapeKind::Text
            | D2ShapeKind::Code
            | D2ShapeKind::Image => Some(PortShape::Square),
            D2ShapeKind::Cylinder => Some(PortShape::Cylinder),
            D2ShapeKind::Step => Some(PortShape::Step),
            D2ShapeKind::Diamond => Some(PortShape::Diamond),
            D2ShapeKind::Oval => Some(PortShape::Oval),
            D2ShapeKind::Circle => Some(PortShape::Circle),
            D2ShapeKind::Hexagon => Some(PortShape::Hexagon),
            D2ShapeKind::Table => Some(PortShape::Table(0)),
            _ => None,
        };
        Some(Self {
            kind,
            declared_type,
            body,
            ports,
        })
    }

    #[must_use]
    pub fn port_policy(&self) -> Option<PortShape> {
        self.ports
    }

    pub fn set_table_columns(&mut self, columns: u16) {
        if let Some(ports) = &mut self.ports {
            ports.set_table_columns(columns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> NodeGeometry {
        NodeGeometry {
            id: "any".into(),
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 50.0,
        }
    }

    #[test]
    fn constructs_each_d2_kind_without_replacing_its_declared_type_or_box() {
        use D2ShapeKind::*;
        let cases = [
            ("", Square),
            ("Square", Square),
            ("RealSquare", RealSquare),
            ("Parallelogram", Parallelogram),
            ("Document", Document),
            ("Cylinder", Cylinder),
            ("Queue", Queue),
            ("Page", Page),
            ("Package", Package),
            ("Step", Step),
            ("Callout", Callout),
            ("StoredData", StoredData),
            ("Person", Person),
            ("C4Person", C4Person),
            ("Diamond", Diamond),
            ("Oval", Oval),
            ("Circle", Circle),
            ("Hexagon", Hexagon),
            ("Cloud", Cloud),
            ("Table", Table),
            ("Class", Class),
            ("Text", Text),
            ("Code", Code),
            ("Image", Image),
        ];
        let bounds = body();
        for (name, kind) in cases {
            let shape = PositionedD2Shape::new(name, &bounds).unwrap();
            assert_eq!(shape.kind, kind);
            assert_eq!(shape.declared_type, name);
            assert!(std::ptr::eq(shape.body, &bounds));
            assert_eq!(
                kind.type_name(),
                if name.is_empty() { "Square" } else { name }
            );
        }
    }

    #[test]
    fn rejects_an_unrecognized_d2_shape_name() {
        assert!(PositionedD2Shape::new("unsupported", &body()).is_none());
    }

    #[test]
    fn unknown_shape_ordinal_returns_an_empty_name() {
        assert_eq!(D2ShapeKind::type_name_for_tag(255), "");
    }

    #[test]
    fn table_shape_starts_without_rows_and_accepts_column_metadata() {
        let bounds = body();
        let mut shape = PositionedD2Shape::new("Table", &bounds).unwrap();
        assert_eq!(shape.port_policy().unwrap().table_columns(), 0);
        shape.set_table_columns(4);
        assert_eq!(shape.port_policy().unwrap().table_columns(), 4);
    }
}
