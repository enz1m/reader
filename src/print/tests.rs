use super::*;
use zbus::zvariant::Str;

fn settings(pairs: &[(&str, &str)]) -> Dict {
    pairs
        .iter()
        .map(|(key, value)| ((*key).into(), OwnedValue::from(Str::from(*value))))
        .collect()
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
