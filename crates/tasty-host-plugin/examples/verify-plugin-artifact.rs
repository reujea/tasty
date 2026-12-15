//! Build-time verifier for the target platform of an official plugin release.
fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [platform, archive, folder] = args.as_slice() else {
        anyhow::bail!("usage: verify-plugin-artifact PLATFORM ARCHIVE EXTRACTED_PLUGIN");
    };
    tasty_host_plugin::package_files::certificate::archive::verify(
        archive.as_ref(),
        folder.as_ref(),
        platform
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("invalid platform"))?,
    )
}
