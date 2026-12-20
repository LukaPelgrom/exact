use crate::{require, Descriptor, Invalid};

/// Each packet starts with version 1 and a record tag. Integers and lengths are big-endian.
pub fn encode<T: Record>(schema: &Descriptor<'_>, record: &T) -> Result<Vec<u8>, Invalid> {
    record.validate(schema)?;
    let mut bytes = Vec::with_capacity(2 + record.encoded_size());
    bytes.push(1);
    bytes.push(T::TAG);
    record.write(&mut bytes)?;
    Ok(bytes)
}

pub fn decode<T: Record>(schema: &Descriptor<'_>, bytes: &[u8]) -> Result<T, Invalid> {
    let record = decode_structure::<T>(bytes)?;
    record.validate(schema)?;
    Ok(record)
}

/// Reads a complete framed record before schema validation.
pub fn decode_structure<T: Record>(mut bytes: &[u8]) -> Result<T, Invalid> {
    require(u8::read(&mut bytes)? == 1, Invalid::Version)?;
    require(u8::read(&mut bytes)? == T::TAG, Invalid::Tag)?;
    let record = T::read(&mut bytes)?;
    finish(bytes)?;
    Ok(record)
}

pub trait Record: Wire {
    const TAG: u8;
    fn validate(&self, schema: &Descriptor<'_>) -> Result<(), Invalid>;
}

pub trait Wire: Sized {
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid>;
    fn read(input: &mut &[u8]) -> Result<Self, Invalid>;
    fn encoded_size(&self) -> usize;
}

macro_rules! record {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Clone, Debug, PartialEq)]
        $(#[$meta])*
        pub struct $name { $(pub $field: $ty),* }
        impl Wire for $name {
            fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
                $(self.$field.write(out)?;)*
                Ok(())
            }
            fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
                Ok(Self { $($field: <$ty>::read(input)?),* })
            }
            fn encoded_size(&self) -> usize {
                0 $(+ self.$field.encoded_size())*
            }
        }
    };
}

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($tag:literal $variant:ident $(($ty:ident))?),* $(,)? }) => {
        #[derive(Clone, Debug, PartialEq)]
        $(#[$meta])*
        pub enum $name { $($variant $(($ty))?),* }
        impl Wire for $name {
            fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
                match self {
                    $(choice!(@pattern value $variant $($ty)?) => {
                        out.push($tag);
                        $(choice!(@value value $ty).write(out)?;)?
                        Ok(())
                    }),*
                }
            }

            fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
                match u8::read(input)? {
                    $($tag => Ok(Self::$variant $( (<$ty>::read(input)?) )?),)*
                    _ => Err(Invalid::Tag),
                }
            }

            fn encoded_size(&self) -> usize {
                match self {
                    $(choice!(@pattern value $variant $($ty)?) => {
                        1 $(+ choice!(@value value $ty).encoded_size())?
                    }),*
                }
            }
        }
    };
    (@pattern $value:ident $variant:ident $ty:ident) => { Self::$variant($value) };
    (@pattern $value:ident $variant:ident) => { Self::$variant };
    (@value $value:ident $ty:ident) => { $value };
}

pub(super) fn finish(bytes: &[u8]) -> Result<(), Invalid> {
    require(bytes.is_empty(), Invalid::Trailing)
}

pub(super) fn take<'a>(input: &mut &'a [u8], count: usize) -> Result<&'a [u8], Invalid> {
    let (head, tail) = input.split_at_checked(count).ok_or(Invalid::Length)?;
    *input = tail;
    Ok(head)
}

pub(super) fn frame(
    out: &mut Vec<u8>,
    write: impl FnOnce(&mut Vec<u8>) -> Result<(), Invalid>,
) -> Result<(), Invalid> {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    write(out)?;
    let bytes = u32::try_from(out.len() - start - 4).map_err(|_| Invalid::Length)?;
    out[start..start + 4].copy_from_slice(&bytes.to_be_bytes());
    Ok(())
}

pub(super) fn framed<'a>(input: &mut &'a [u8]) -> Result<&'a [u8], Invalid> {
    let count = u32::read(input)? as usize;
    take(input, count)
}

impl Wire for u8 {
    #[inline]
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
        out.push(*self);
        Ok(())
    }
    #[inline]
    fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
        Ok(take(input, 1)?[0])
    }
    #[inline]
    fn encoded_size(&self) -> usize {
        1
    }
}

macro_rules! fixed {
    ($($ty:ty),+) => {$(
        impl Wire for $ty {
            #[inline]
            fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
                out.extend_from_slice(&self.to_be_bytes());
                Ok(())
            }
            #[inline]
            fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
                let bytes = take(input, size_of::<Self>())?;
                Ok(Self::from_be_bytes(bytes.try_into().unwrap()))
            }
            #[inline]
            fn encoded_size(&self) -> usize {
                size_of::<Self>()
            }
        }
    )+};
}
fixed!(u32, u64, i64);

impl Wire for f64 {
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
        canonical(*self)?.to_bits().write(out)
    }
    fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
        let number = Self::from_bits(u64::read(input)?);
        require(
            canonical(number)?.to_bits() == number.to_bits(),
            Invalid::Number,
        )?;
        Ok(number)
    }
    #[inline]
    fn encoded_size(&self) -> usize {
        8
    }
}

pub(super) fn canonical(number: f64) -> Result<f64, Invalid> {
    require(number.is_finite(), Invalid::Number)?;
    Ok(if number == 0.0 { 0.0 } else { number })
}

impl Wire for bool {
    #[inline]
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
        out.push(u8::from(*self));
        Ok(())
    }
    fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
        match u8::read(input)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Invalid::Tag),
        }
    }
    #[inline]
    fn encoded_size(&self) -> usize {
        1
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
        u32::try_from(self.len())
            .map_err(|_| Invalid::Length)?
            .write(out)?;
        for element in self {
            element.write(out)?;
        }
        Ok(())
    }
    fn encoded_size(&self) -> usize {
        4 + self.iter().map(Wire::encoded_size).sum::<usize>()
    }
    fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
        let count = u32::read(input)? as usize;
        require(count <= input.len(), Invalid::Length)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let first = T::read(input)?;
        // Never reserve from an untrusted count alone: cap initial allocation at ~4 KiB and by
        // remaining wire bytes (every wire item consumes at least one byte).
        let by_bytes = (4096 / std::mem::size_of::<T>().max(1)).max(1);
        let reserve = count.min(by_bytes).min(input.len().saturating_add(1));
        let mut items = Vec::with_capacity(reserve);
        items.push(first);
        for _ in 1..count {
            items.push(T::read(input)?);
        }
        Ok(items)
    }
}

impl Wire for String {
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
        u32::try_from(self.len())
            .map_err(|_| Invalid::Length)?
            .write(out)?;
        out.extend_from_slice(self.as_bytes());
        Ok(())
    }
    fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
        let raw = framed(input)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| Invalid::Text)
    }
    #[inline]
    fn encoded_size(&self) -> usize {
        4 + self.len()
    }
}

impl<T: Wire> Wire for Option<T> {
    fn write(&self, out: &mut Vec<u8>) -> Result<(), Invalid> {
        self.is_some().write(out)?;
        if let Some(value) = self {
            value.write(out)?;
        }
        Ok(())
    }
    fn read(input: &mut &[u8]) -> Result<Self, Invalid> {
        bool::read(input)?.then(|| T::read(input)).transpose()
    }
    #[inline]
    fn encoded_size(&self) -> usize {
        1 + self.as_ref().map_or(0, Wire::encoded_size)
    }
}
