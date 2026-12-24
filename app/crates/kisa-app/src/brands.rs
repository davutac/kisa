//! Demo mode's senders have no logos to look for, and it never uses the network.

use kisa_mail::Fut;
use kisa_services::brands::BrandSource;

pub struct NoBrands;

impl BrandSource for NoBrands {
    fn records<'a>(&'a self, _: &'a str) -> Fut<'a, Option<Vec<String>>> {
        Box::pin(async { None })
    }

    fn download<'a>(&'a self, _: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        Box::pin(async { None })
    }
}
