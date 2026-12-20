use anyhow::Result;
use snob_core::Epoch;
use snob_core::model::printable;
use snob_ig::error::IgError;
use snob_ig::model::post::{Comment, CommentsPage};
use snob_ig::pace::Pace;
use snob_ig::shortcode::{CommentPk, MediaPk};

use super::{Post, digits};
use crate::actions::lists::rest_before_a_page;
use crate::session::app::Acting;

#[derive(Debug, Clone)]
pub struct CommentLine {
    pub author: String,
    pub text: String,
    pub at: Epoch,
    pub likes: u64,
    pub replies_count: u64,
    pub replies: Vec<CommentLine>,
    pub pk: Option<String>,
    pub author_pk: Option<String>,
    pub author_picture: Option<String>,
    pub more_replies: Option<bool>,
    pub edited: Option<bool>,
}

impl CommentLine {
    pub fn replies_missing(&self) -> bool {
        self.more_replies.is_none()
            && self.replies_count > u64::try_from(self.replies.len()).unwrap_or(u64::MAX)
    }

    pub fn comment_pk(&self) -> Option<CommentPk> {
        self.pk.as_deref().and_then(CommentPk::parse)
    }

    fn from(comment: &Comment) -> Self {
        Self {
            author: printable(
                comment
                    .user
                    .as_ref()
                    .and_then(|u| u.username.as_deref())
                    .unwrap_or("someone"),
            ),
            text: printable(comment.text.as_deref().unwrap_or_default()),
            at: comment.created_at,
            likes: comment.comment_like_count.unwrap_or(0),
            replies_count: comment.child_comment_count.unwrap_or(0),
            replies: comment
                .preview_child_comments
                .iter()
                .map(Self::from)
                .collect(),
            pk: comment.pk.as_deref().and_then(digits),
            author_pk: comment
                .user
                .as_ref()
                .and_then(|u| u.pk.as_deref())
                .and_then(digits),
            author_picture: comment
                .user
                .as_ref()
                .and_then(|u| u.profile_pic_url.clone())
                .filter(|url| !url.is_empty()),
            more_replies: None,
            edited: comment.is_edited,
        }
    }
}

pub const MOST_THREADS: usize = 10;

#[derive(Debug, Clone)]
pub struct Thread {
    pub comment: CommentPk,
    pub found: bool,
    pub count: Option<u64>,
    pub more: bool,
    pub replies: Vec<CommentLine>,
}

impl Thread {
    fn not_found(comment: CommentPk) -> Self {
        Self {
            comment,
            found: false,
            count: None,
            more: false,
            replies: Vec::new(),
        }
    }

    fn fill(&self, line: &mut CommentLine) {
        if self.found {
            line.replies.clone_from(&self.replies);
            line.more_replies = Some(self.more);
        }
    }
}

pub async fn read_thread(app: &Acting, post: &Post, comment: CommentPk) -> Result<Thread> {
    thread_on(app, post.pk, &post.page(), comment).await
}

pub(super) async fn thread_on(
    app: &Acting,
    pk: MediaPk,
    from: &str,
    comment: CommentPk,
) -> Result<Thread> {
    let page = match app.client().comment_replies(pk, comment, from).await {
        Ok(page) => page,
        Err(IgError::NotFound { .. }) => return Ok(Thread::not_found(comment)),
        Err(IgError::Unexpected { status, .. }) if (400..500).contains(&status) => {
            return Ok(Thread::not_found(comment));
        }
        Err(e) => return Err(e.into()),
    };
    if !page.is_on(pk) {
        return Ok(Thread::not_found(comment));
    }
    Ok(Thread {
        comment,
        found: true,
        count: page.child_comment_count,
        more: page.more(),
        replies: page.child_comments.iter().map(CommentLine::from).collect(),
    })
}

pub fn threads_to_read(comments: &Comments, first: usize) -> Vec<CommentPk> {
    comments
        .lines
        .iter()
        .filter(|line| line.replies_missing())
        .filter_map(CommentLine::comment_pk)
        .take(first)
        .collect()
}

pub async fn read_threads(
    app: &Acting,
    post: &Post,
    comments: &mut Comments,
    first: usize,
    of: &[CommentPk],
) -> Result<Option<Vec<Thread>>> {
    let mut asked = threads_to_read(comments, first);
    for comment in of {
        if !asked.contains(comment) {
            asked.push(*comment);
        }
    }
    asked.truncate(MOST_THREADS);
    let pace = Pace::for_comments();
    let mut read: Vec<Thread> = Vec::new();
    for comment in asked {
        if rest_before_a_page(app, "the replies").await? || app.client().step_between(&pace).await {
            return Ok(None);
        }
        let thread = read_thread(app, post, comment).await?;
        if let Some(line) = comments
            .lines
            .iter_mut()
            .find(|line| line.comment_pk() == Some(comment))
        {
            thread.fill(line);
        }
        read.push(thread);
    }
    Ok(Some(
        of.iter()
            .filter_map(|comment| read.iter().find(|t| t.comment == *comment).cloned())
            .collect(),
    ))
}

pub async fn replies_under(app: &Acting, post: &Post, line: &mut CommentLine) -> Result<bool> {
    let Some(comment) = line.comment_pk() else {
        return Ok(false);
    };
    let thread = read_thread(app, post, comment).await?;
    thread.fill(line);
    Ok(thread.found)
}

#[derive(Debug, Clone, Default)]
pub struct Comments {
    pub lines: Vec<CommentLine>,
    pub next: Option<String>,
    pub total: Option<u64>,
}

impl Comments {
    pub(super) fn take(&mut self, page: &CommentsPage) {
        self.lines
            .extend(page.comments.iter().map(CommentLine::from));
        self.next = page.next().map(str::to_string);
        self.total = page.comment_count.or(self.total);
    }
}

pub async fn more_comments(app: &Acting, post: &Post, comments: &mut Comments) -> Result<bool> {
    more_comments_on(app, post.pk, &post.page(), comments).await
}

pub(super) async fn more_comments_on(
    app: &Acting,
    pk: MediaPk,
    from: &str,
    comments: &mut Comments,
) -> Result<bool> {
    let Some(after) = comments.next.clone() else {
        return Ok(false);
    };
    let page = app.client().media_comments(pk, Some(&after), from).await?;
    comments.take(&page);
    Ok(true)
}

pub async fn first_comments(app: &Acting, post: &Post) -> Result<Comments> {
    let mut comments = Comments::default();
    comments.take(
        &app.client()
            .media_comments(post.pk, None, &post.page())
            .await?,
    );
    Ok(comments)
}

pub const MOST_COMMENT_PAGES: u32 = 20;

pub async fn read_on(
    app: &Acting,
    post: &Post,
    mut comments: Comments,
    pages: u32,
) -> Result<Option<Comments>> {
    let pace = Pace::for_comments();
    for _ in 1..pages.min(MOST_COMMENT_PAGES) {
        if comments.next.is_none() {
            break;
        }
        if rest_before_a_page(app, "the comments").await? || app.client().step_between(&pace).await
        {
            return Ok(None);
        }
        more_comments(app, post, &mut comments).await?;
    }
    Ok(Some(comments))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_comment_caps_are_the_documented_ones() {
        assert_eq!(MOST_COMMENT_PAGES, 20, "at most 20 comment pages per read");
        assert_eq!(MOST_THREADS, 10, "at most 10 reply threads per read");
    }

    #[test]
    fn a_comment_keeps_its_authors_id_and_picture_and_a_reply_its_own() {
        let comment: Comment = serde_json::from_value(serde_json::json!({
            "pk": "18000000000000001",
            "text": "words",
            "user": {
                "pk": "7",
                "username": "someone",
                "profile_pic_url": "https://cdn.test/7.jpg",
            },
            "preview_child_comments": [{
                "pk": "18000000000000002",
                "user": { "pk": 8, "username": "another", "profile_pic_url": "" },
            }],
        }))
        .unwrap();
        let line = CommentLine::from(&comment);
        assert_eq!(line.author_pk.as_deref(), Some("7"));
        assert_eq!(
            line.author_picture.as_deref(),
            Some("https://cdn.test/7.jpg")
        );
        let reply = &line.replies[0];
        assert_eq!(reply.author_pk.as_deref(), Some("8"), "a number as well");
        assert_eq!(reply.author_picture, None, "an empty address is none");
    }
}
