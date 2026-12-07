/// The kind of item prost-build puts an attribute on.
#[derive(Debug, Clone, Copy)]
pub(crate) enum AttributeTarget {
    Message,
    /// Enums, and oneofs, which prost generates as enums.
    Enum,
    /// Message fields, oneof variants and enum variants.
    Field,
}

/// Attributes for prost-build to add to the items it generates, by proto path.
#[derive(Default)]
pub(crate) struct Attributes(pub Vec<(AttributeTarget, String, syn::Attribute)>);

impl Attributes {
    pub(crate) fn message_config(&mut self, path: &str) -> ItemAttributes<'_> {
        self.item(AttributeTarget::Message, path)
    }

    pub(crate) fn enum_config(&mut self, path: &str) -> ItemAttributes<'_> {
        self.item(AttributeTarget::Enum, path)
    }

    fn item(&mut self, target: AttributeTarget, path: &str) -> ItemAttributes<'_> {
        ItemAttributes {
            attributes: self,
            target,
            path: path.to_owned(),
        }
    }
}

/// Adds attributes to one message, enum or oneof and to its members.
pub(crate) struct ItemAttributes<'a> {
    attributes: &'a mut Attributes,
    target: AttributeTarget,
    path: String,
}

impl ItemAttributes<'_> {
    pub(crate) fn attribute(&mut self, attr: syn::Attribute) {
        self.attributes
            .0
            .push((self.target, self.path.clone(), attr));
    }

    pub(crate) fn field_attribute(&mut self, field: &str, attr: syn::Attribute) {
        let path = format!("{}.{field}", self.path);

        self.attributes.0.push((AttributeTarget::Field, path, attr));
    }

    pub(crate) fn oneof_config(&mut self, oneof: &str) -> ItemAttributes<'_> {
        let path = format!("{}.{oneof}", self.path);

        self.attributes.item(AttributeTarget::Enum, &path)
    }
}
