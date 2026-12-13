use anyhow::Result;
use windows::{
    Security::Cryptography::{CryptographicBuffer, DataProtection::DataProtectionProvider},
    Storage::Streams::{DataReader, IBuffer},
    core::h,
};
use zeroize::Zeroizing;

pub(super) fn protect(plain: &[u8]) -> Result<Vec<u8>> {
    let provider = DataProtectionProvider::CreateOverloadExplicit(h!("LOCAL=user"))?;
    let input = CryptographicBuffer::CreateFromByteArray(plain)?;
    read_buffer(provider.ProtectAsync(&input)?.join()?)
}

pub(super) fn unprotect(cipher: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let provider = DataProtectionProvider::new()?;
    let input = CryptographicBuffer::CreateFromByteArray(cipher)?;
    read_buffer(provider.UnprotectAsync(&input)?.join()?).map(Zeroizing::new)
}

fn read_buffer(buffer: IBuffer) -> Result<Vec<u8>> {
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
