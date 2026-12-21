//! RustCrypto AES-GCM for AES-192, non-default nonces and explicit 96–128 bit tags.
//! Only provider-supported tag sizes are accepted. Never compare tags in JS.
use super::{auth, invalid, R};
use aes::{Aes128, Aes192, Aes256};
use aes_gcm::{
    aead::{Nonce, Tag},
    AeadInPlace, AesGcm, KeyInit,
};
use cipher::typenum::{self, Unsigned};

struct Request<'a> {
    key: &'a [u8],
    iv: &'a [u8],
    aad: &'a [u8],
    body: &'a mut [u8],
    tag: Option<&'a [u8]>,
}

impl Request<'_> {
    fn execute<C: AeadInPlace + KeyInit>(self) -> R<Vec<u8>> {
        if self.iv.len() != C::NonceSize::USIZE {
            return Err(invalid());
        }
        let cipher = C::new_from_slice(self.key).map_err(|_| invalid())?;
        let iv = Nonce::<C>::from_slice(self.iv);
        match self.tag {
            None => cipher
                .encrypt_in_place_detached(iv, self.aad, self.body)
                .map(|tag| tag.to_vec())
                .map_err(|_| auth()),
            Some(tag) if tag.len() == C::TagSize::USIZE => {
                cipher
                    .decrypt_in_place_detached(iv, self.aad, self.body, Tag::<C>::from_slice(tag))
                    .map_err(|_| auth())?;
                Ok(Vec::new())
            }
            _ => Err(auth()),
        }
    }
}

pub(super) fn valid_iv(len: usize) -> bool {
    matches!(len, 1..=16 | 24 | 32 | 48 | 64 | 96 | 128)
        || (cfg!(target_os = "linux") && (17..=256).contains(&len))
}

pub(super) fn apply(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    body: &mut [u8],
    tag: Option<&[u8]>,
    size: usize,
) -> R<Vec<u8>> {
    let request = Request {
        key,
        iv,
        aad,
        body,
        tag,
    };
    macro_rules! run {
        ($n:ident, $t:ident) => {
            match key.len() {
                16 => request.execute::<AesGcm<Aes128, typenum::$n, typenum::$t>>(),
                24 => request.execute::<AesGcm<Aes192, typenum::$n, typenum::$t>>(),
                32 => request.execute::<AesGcm<Aes256, typenum::$n, typenum::$t>>(),
                _ => Err(invalid()),
            }
        };
    }
    macro_rules! dispatch {
        ($($n:ident),+) => {
            match (iv.len(),size) {
                $((typenum::$n::USIZE,16) => run!($n,U16),)+
                (12,12) => run!(U12,U12),
                (12,13) => run!(U12,U13),
                (12,14) => run!(U12,U14),
                (12,15) => run!(U12,U15),
                (32,12) => run!(U32,U12),
                (32,13) => run!(U32,U13),
                (32,14) => run!(U32,U14),
                (32,15) => run!(U32,U15),
                (16,12) => run!(U16,U12),
                (16,13) => run!(U16,U13),
                (16,14) => run!(U16,U14),
                (16,15) => run!(U16,U15),
                _ => Err("ERR_CRYPTO_INVALID_IV: unsupported GCM IV/tag length combination".into()),
            }
        };
    }
    dispatch!(
        U1, U2, U3, U4, U5, U6, U7, U8, U9, U10, U11, U12, U13, U14, U15, U16, U17, U18, U19, U20,
        U21, U22, U23, U24, U25, U26, U27, U28, U29, U30, U31, U32, U33, U34, U35, U36, U37, U38,
        U39, U40, U41, U42, U43, U44, U45, U46, U47, U48, U49, U50, U51, U52, U53, U54, U55, U56,
        U57, U58, U59, U60, U61, U62, U63, U64, U65, U66, U67, U68, U69, U70, U71, U72, U73, U74,
        U75, U76, U77, U78, U79, U80, U81, U82, U83, U84, U85, U86, U87, U88, U89, U90, U91, U92,
        U93, U94, U95, U96, U97, U98, U99, U100, U101, U102, U103, U104, U105, U106, U107, U108,
        U109, U110, U111, U112, U113, U114, U115, U116, U117, U118, U119, U120, U121, U122, U123,
        U124, U125, U126, U127, U128, U129, U130, U131, U132, U133, U134, U135, U136, U137, U138,
        U139, U140, U141, U142, U143, U144, U145, U146, U147, U148, U149, U150, U151, U152, U153,
        U154, U155, U156, U157, U158, U159, U160, U161, U162, U163, U164, U165, U166, U167, U168,
        U169, U170, U171, U172, U173, U174, U175, U176, U177, U178, U179, U180, U181, U182, U183,
        U184, U185, U186, U187, U188, U189, U190, U191, U192, U193, U194, U195, U196, U197, U198,
        U199, U200, U201, U202, U203, U204, U205, U206, U207, U208, U209, U210, U211, U212, U213,
        U214, U215, U216, U217, U218, U219, U220, U221, U222, U223, U224, U225, U226, U227, U228,
        U229, U230, U231, U232, U233, U234, U235, U236, U237, U238, U239, U240, U241, U242, U243,
        U244, U245, U246, U247, U248, U249, U250, U251, U252, U253, U254, U255, U256
    )
}

#[cfg(target_os = "linux")]
pub(super) fn ocb(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    body: &mut [u8],
    tag: Option<&[u8]>,
    size: usize,
) -> R<Vec<u8>> {
    use ocb3::Ocb3;
    let request = Request {
        key,
        iv,
        aad,
        body,
        tag,
    };
    macro_rules! run {
        ($n:ident,$t:ident) => {
            match key.len() {
                16 => request.execute::<Ocb3<Aes128, typenum::$n, typenum::$t>>(),
                24 => request.execute::<Ocb3<Aes192, typenum::$n, typenum::$t>>(),
                32 => request.execute::<Ocb3<Aes256, typenum::$n, typenum::$t>>(),
                _ => Err(invalid()),
            }
        };
    }
    macro_rules! dispatch {
        ($($n:ident),+) => {
            match (iv.len(),size) {
                $((typenum::$n::USIZE,12)=>run!($n,U12),
                  (typenum::$n::USIZE,16)=>run!($n,U16),)+
                _=>Err(invalid())
            }
        };
    }
    dispatch!(U6, U7, U8, U9, U10, U11, U12, U13, U14, U15)
}
