use super::*;
use zbus::zvariant::Str;

fn settings(pairs: &[(&str, &str)]) -> Dict {
    pairs
        .iter()
        .map(|(key, value)| ((*key).into(), OwnedValue::from(Str::from(*value))))
        .collect()
}

#[test]
fn print_renders_the_selected_pages_for_each_copy() {
    let source = Source {
        file: File::open("tests/fixtures/test-multipage.pdf").unwrap(),
        password: None,
        title: "Test PDF".into(),
        page_count: 5,
        current_page: 0,
    };
    let settings = settings(&[
        ("print-pages", "ranges"),
        ("page-ranges", "1,3-4"),
        ("n-copies", "2"),
    ]);
    let setup = Dict::from([
        ("Width".into(), 210.0.into()),
        ("Height".into(), 297.0.into()),
    ]);
    let plan = PrintPlan::new(&settings, &setup, source.page_count, 0, true).unwrap();
    assert_eq!(plan.pages().collect::<Vec<_>>(), [1, 3, 4, 1, 3, 4]);
    let file = render(source, plan, || false).unwrap();
    let pdf = lopdf::Document::load_from(file).unwrap();
    assert_eq!(pdf.get_pages().len(), 6);
    let first = pdf.get_pages()[&1];
    let page = pdf.get_dictionary(first).unwrap();
    let media = page.get(b"MediaBox").unwrap().as_array().unwrap();
    assert!((media[2].as_float().unwrap() - 595.28).abs() < 0.1);
}

#[test]
fn print_range_is_zero_based_and_clipped_to_the_document() {
    assert_eq!(page_ranges("1-2,2,4-99999999", 6).unwrap(), [1, 2, 4, 5]);
    assert!(page_ranges("3-1", 6).is_err());
    let settings = settings(&[("print-pages", "ranges"), ("page-ranges", "8-10")]);
    assert!(PrintPlan::new(&settings, &Dict::new(), 6, 0, true).is_err());
}

#[test]
fn print_current_page_and_delegate_copies_to_the_desktop_when_supported() {
    let settings = settings(&[("print-pages", "current"), ("n-copies", "4")]);
    let plan = PrintPlan::new(&settings, &Dict::new(), 5, 2, false).unwrap();
    assert_eq!(plan.pages().collect::<Vec<_>>(), [2]);
}

#[test]
fn cancelled_render_does_not_produce_a_spool_file() {
    let source = Source {
        file: File::open("tests/fixtures/test-multipage.pdf").unwrap(),
        password: None,
        title: "Test PDF".into(),
        page_count: 5,
        current_page: 0,
    };
    let plan = PrintPlan::new(&Dict::new(), &Dict::new(), 5, 0, true).unwrap();
    assert!(render(source, plan, || true).is_err());
}

#[test]
fn print_scales_the_original_page_before_placing_it_on_paper() {
    for (mode, small, large) in [("auto", 1.0, 0.5), ("fit", 2.0, 0.5), ("none", 1.0, 1.0)] {
        let options = settings(&[("print-scaling", mode)]);
        let plan = PrintPlan::new(&options, &Dict::new(), 1, 0, true).unwrap();
        assert_eq!(plan.scaling.factor((400.0, 600.0), (200.0, 300.0)), small);
        assert_eq!(plan.scaling.factor((400.0, 600.0), (800.0, 600.0)), large);
    }
}

#[test]
fn print_duplex_starts_each_collated_copy_on_a_new_sheet() {
    for (duplex, expected) in [("vertical", 7), ("horizontal", 7), ("simplex", 6)] {
        let options = settings(&[
            ("print-pages", "ranges"),
            ("page-ranges", "1-3"),
            ("n-copies", "2"),
            ("duplex", duplex),
        ]);
        let source = Source {
            file: File::open("tests/fixtures/test-multipage.pdf").unwrap(),
            password: None,
            title: "Test PDF".into(),
            page_count: 5,
            current_page: 0,
        };
        let plan = PrintPlan::new(&options, &Dict::new(), 5, 0, true).unwrap();
        let file = render(source, plan, || false).unwrap();
        assert_eq!(
            lopdf::Document::load_from(file).unwrap().get_pages().len(),
            expected
        );
    }
}
