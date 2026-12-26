use enzui_iced_widgets::about_dialog::AppAbout;

pub(crate) const INFO: AppAbout = AppAbout {
    name: "Reader",
    icon: include_bytes!("../assets/dev.enzim.Reader.svg"),
    description: "Read and annotate PDF, EPUB and CBZ documents.",
    version: env!("CARGO_PKG_VERSION"),
    license: env!("CARGO_PKG_LICENSE"),
    repository: env!("CARGO_PKG_REPOSITORY"),
};
