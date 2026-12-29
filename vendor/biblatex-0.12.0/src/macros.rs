macro_rules! fields {
    ($($name:ident, $set:ident: $field:literal $(=> $ret:ty)?),* $(,)*) => {
        $(
            #[doc = concat!("Get the `", $field, "` field.")]
            pub fn $name(&self) -> Result<fields!(@ret $($ret)?), RetrievalError> {
                self
                    .get($field)
                    .ok_or_else(|| RetrievalError::Missing($field.to_string()))
                    $(?.parse::<$ret>().map_err(Into::into))?
            }

            fields!(@set $set => $field, $($ret)?);
        )*
    };

    (@ret) => {ChunksRef<'_>};
    (@ret $ret:ty) => {$ret};

    (@set $set:ident => $field:literal, ) => {
        #[doc = concat!("Set the value of the `", $field, "` field.")]
        pub fn $set(&mut self, item: Chunks) {
            self.set($field, item);
        }
    };
    (@set $set:ident => $field:literal, $ty:ty) => {
        #[doc = concat!("Set the value of the `", $field, "` field.")]
        pub fn $set(&mut self, item: $ty) {
            self.set($field, item.to_chunks());
        }
    };
}

pub(crate) use fields;

macro_rules! alias_fields {
    ($($name:ident, $set:ident: $field:literal | $alias:literal $(=> $ret:ty)?),* $(,)*) => {
        $(
            #[doc = concat!("Get the `", $field, "` field, falling back on `", $alias, "`
                     if `", $field, "` is empty.")]
            pub fn $name(&self) -> Result<fields!(@ret $($ret)?), RetrievalError> {
                self.get($field)
                    .or_else(|| self.get($alias))
                    .ok_or_else(|| RetrievalError::Missing($field.to_string()))
                    $(?.parse::<$ret>().map_err(Into::into))?
            }

            fields!(@set $set => $field, $($ret)?);
        )*
    };
}

pub(crate) use alias_fields;

macro_rules! date_fields {
    ($($name:ident, $set:ident: $prefix:literal),* $(,)*) => {
        $(
            #[doc = concat!("Get the `", $prefix, "date` field, falling back on the
                     `", $prefix, "year`, `", $prefix, "month`, and
                     `", $prefix, "day` fields if it is not present.")]
            pub fn $name(&self) -> Result<PermissiveType<Date>, RetrievalError> {
                if let Some(chunks) = self.get(concat!($prefix, "date")) {
                    chunks.parse::<Date>()
                        .map(|d| PermissiveType::Typed(d))
                        .or_else(|_| Ok::<_, RetrievalError>(PermissiveType::Chunks(chunks.to_vec())))
                } else {
                    Ok(PermissiveType::Typed(Date::parse_three_fields(
                        self.get(concat!($prefix, "year")).ok_or_else(|| RetrievalError::Missing("year".to_string()))?,
                        self.get(concat!($prefix, "month")),
                        self.get(concat!($prefix, "day")),
                    )?))
                }.map_err(Into::into)
            }

            #[doc = concat!("Set the value of the `", $prefix, "date` field, removing the
                     `", $prefix, "year`, `", $prefix, "month`, and
                     `", $prefix, "day` fields if present.")]
            pub fn $set(&mut self, item: PermissiveType<Date>) {
                self.set(concat!($prefix, "date"), item.to_chunks());
                self.remove(concat!($prefix, "year"));
                self.remove(concat!($prefix, "month"));
                self.remove(concat!($prefix, "day"));
            }
        )*
    };
}

pub(crate) use date_fields;
