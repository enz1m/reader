use super::*;

fn app_reading_fixture_copy(dir: &std::path::Path, fixture: &str) -> (App, std::path::PathBuf) {
    let path = dir.join("selectable.pdf");
    std::fs::copy(format!("tests/fixtures/{fixture}"), &path).unwrap();
    let mut app = app();
    // Annotation writes are refused until the native annotation scan settles.
    app.open_settled_for_test(path.clone());
    let _ = app.update(Msg::WindowResized(iced::Size::new(DESKTOP_W, DESKTOP_H)));
    (app, path)
}

#[test]
fn signing_writes_a_signed_copy_and_opens_it() {
    let dir = fresh_annotation_root();
    let (mut app, _pdf) = app_reading_fixture_copy(&dir, "multiline-prose.pdf");

    let p12 = dir.join("signer.p12");
    {
        use openssl::{asn1::Asn1Time, hash::MessageDigest, pkey::PKey, rsa::Rsa, x509};
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = x509::X509NameBuilder::new().unwrap();
        name.append_entry_by_text("CN", "Ada Lovelace").unwrap();
        let name = name.build();
        let mut cert = x509::X509::builder().unwrap();
        cert.set_subject_name(&name).unwrap();
        cert.set_issuer_name(&name).unwrap();
        cert.set_pubkey(&key).unwrap();
        cert.set_not_before(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        cert.set_not_after(&Asn1Time::days_from_now(30).unwrap())
            .unwrap();
        cert.sign(&key, MessageDigest::sha256()).unwrap();
        let der = openssl::pkcs12::Pkcs12::builder()
            .pkey(&key)
            .cert(&cert.build())
            .build2("pw")
            .unwrap()
            .to_der()
            .unwrap();
        std::fs::write(&p12, der).unwrap();
    }

    let _ = app.update(Msg::OpenSignDialog);
    assert_eq!(app.model().overlay, Some(crate::model::Overlay::Sign));
    let _ = app.update(Msg::SignNameChanged("Ada Lovelace".into()));
    app.model_mut().signing.as_mut().unwrap().certificate = Some(p12.clone());
    let _ = app.update(Msg::SignPasswordChanged("wrong".into()));
    let _ = crate::overlay_focus::dismiss(
        app.model_mut(),
        enzui_iced_core::modal::DismissCause::Escape,
    );
    let _ = app.update(Msg::OpenSignDialog);
    let resumed = app.model().signing.as_ref().unwrap();
    assert_eq!(resumed.name, "Ada Lovelace");
    assert_eq!(resumed.certificate.as_ref(), Some(&p12));
    assert_eq!(resumed.password, "wrong");
    let _ = app.update(Msg::PlaceSignature);
    assert!(
        app.model().signing.as_ref().unwrap().error.is_some(),
        "a wrong password is said in the dialog"
    );
    let _ = app.update(Msg::SignPasswordChanged("pw".into()));
    let _ = app.update(Msg::PlaceSignature);
    assert!(app.model().signing.as_ref().unwrap().placing);
    assert_eq!(app.model().overlay, None, "placing closes the dialog");

    let _ = app.update(Msg::SignaturePointer {
        page: 0,
        at: iced::Point::new(400.0, 900.0),
        displayed: iced::Size::new(820.0, 1061.0),
    });
    let _ = app.update(Msg::SignatureClicked(0));
    let placed = app
        .model()
        .signing
        .as_ref()
        .unwrap()
        .placed
        .expect("placed");
    assert!(
        placed.y < 300.0,
        "low on the page is near the PDF's bottom: {placed:?}"
    );

    let destination = dir.join("contract-signed.pdf");
    let task = app.write_signed_copy(destination.clone());
    for message in crate::app::drain_task(task) {
        app.drive_pdf_mutation(message);
    }
    assert!(app.model().signing.is_none(), "the flow is over");
    assert_eq!(
        app.model().file_path.as_deref(),
        Some(destination.as_path()),
        "the signed copy is what is open now"
    );
    let doc = lopdf::Document::load(&destination).unwrap();
    let page = *doc.get_pages().get(&1).unwrap();
    let (inline, referenced) = doc.get_page_resources(page).unwrap();
    let dicts = inline.into_iter().chain(
        referenced
            .iter()
            .filter_map(|id| doc.get_dictionary(*id).ok()),
    );
    let has_image = dicts
        .filter_map(|r| r.get(b"XObject").ok())
        .filter_map(|x| match x {
            lopdf::Object::Reference(id) => doc.get_dictionary(*id).ok(),
            other => other.as_dict().ok(),
        })
        .any(|x| x.iter().any(|(name, _)| name.starts_with(b"Sig")));
    assert!(has_image, "the page carries the signature image");
    let bytes = std::fs::read(&destination).unwrap();
    assert!(
        bytes.windows(19).any(|w| w == b"adbe.pkcs7.detached"),
        "the copy carries a certificate signature"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
