# Outbox relay target (SQS) and export bucket (S3).
# Shared by the AWS platform module and the local MiniStack environment.
resource "aws_sqs_queue" "events_dlq" {
  name                      = var.dlq_name
  sqs_managed_sse_enabled   = var.sqs_managed_sse
  message_retention_seconds = 1209600
}

resource "aws_sqs_queue" "events" {
  name                       = var.queue_name
  sqs_managed_sse_enabled    = var.sqs_managed_sse
  visibility_timeout_seconds = 60
  redrive_policy = var.enable_redrive ? jsonencode({
    deadLetterTargetArn = aws_sqs_queue.events_dlq.arn
    maxReceiveCount     = 5
  }) : null
}

resource "aws_s3_bucket" "exports" {
  bucket        = var.bucket_name
  bucket_prefix = var.bucket_name == null ? var.bucket_prefix : null
  force_destroy = var.allow_destroy_with_data

  lifecycle {
    precondition {
      condition     = (var.bucket_name != null) != (var.bucket_prefix != null)
      error_message = "Set exactly one of bucket_name or bucket_prefix."
    }
  }
}

resource "aws_s3_bucket_public_access_block" "exports" {
  count = var.block_public_access ? 1 : 0

  bucket                  = aws_s3_bucket.exports.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "exports" {
  count = var.ownership_controls ? 1 : 0

  bucket = aws_s3_bucket.exports.id
  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_server_side_encryption_configuration" "exports" {
  count = var.bucket_sse ? 1 : 0

  bucket = aws_s3_bucket.exports.id
  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

resource "aws_s3_bucket_versioning" "exports" {
  count = var.versioning ? 1 : 0

  bucket = aws_s3_bucket.exports.id
  versioning_configuration {
    status = "Enabled"
  }
}

data "aws_iam_policy_document" "exports_tls_only" {
  count = var.enforce_tls ? 1 : 0

  statement {
    sid     = "DenyInsecureTransport"
    effect  = "Deny"
    actions = ["s3:*"]
    resources = [
      aws_s3_bucket.exports.arn,
      "${aws_s3_bucket.exports.arn}/*",
    ]
    principals {
      type        = "*"
      identifiers = ["*"]
    }
    condition {
      test     = "Bool"
      variable = "aws:SecureTransport"
      values   = ["false"]
    }
  }
}

resource "aws_s3_bucket_policy" "exports" {
  count = var.enforce_tls ? 1 : 0

  bucket     = aws_s3_bucket.exports.id
  policy     = data.aws_iam_policy_document.exports_tls_only[0].json
  depends_on = [aws_s3_bucket_public_access_block.exports]
}
