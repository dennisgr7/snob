use std::io;

use crate::store::paths::AppPaths;

use crate::platform::system::local_socket::{self, Endpoint};
pub(super) use crate::platform::system::local_socket::{
    Listener, Owner, ServerStream, Stream, nobody_there, owner_of,
};

const OWNER: Endpoint = Endpoint {
    file: "browser-owner",
    pipe: "browsers",
};

pub(super) fn bind(paths: &AppPaths) -> io::Result<Option<Listener>> {
    local_socket::bind(paths, &OWNER)
}

pub(super) async fn connect(paths: &AppPaths) -> io::Result<Stream> {
    local_socket::connect(paths, &OWNER).await
}
