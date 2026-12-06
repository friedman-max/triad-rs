data "aws_caller_identity" "current" {}
data "aws_partition" "current" {}

# Only fetched when this module creates the provider. An account that already
# has one for token.actions.githubusercontent.com sets create_oidc_provider = false
# and passes existing_oidc_provider_arn (or imports the resource). A second
# CreateOpenIDConnectProvider for the same URL fails.
data "tls_certificate" "github" {
  count = var.create_oidc_provider ? 1 : 0
  url   = "https://token.actions.githubusercontent.com"
}

resource "aws_iam_openid_connect_provider" "github" {
  count          = var.create_oidc_provider ? 1 : 0
  url            = "https://token.actions.githubusercontent.com"
  client_id_list = ["sts.amazonaws.com"]
  # AWS no longer checks this thumbprint for GitHub; the API still requires one.
  thumbprint_list = [data.tls_certificate.github[0].certificates[0].sha1_fingerprint]
}

check "existing_provider" {
  assert {
    condition     = var.create_oidc_provider || var.existing_oidc_provider_arn != null
    error_message = "Set existing_oidc_provider_arn when create_oidc_provider is false."
  }
}

locals {
  oidc_provider_arn = var.create_oidc_provider ? aws_iam_openid_connect_provider.github[0].arn : var.existing_oidc_provider_arn
  state_keys        = [for prefix in var.state_key_prefixes : "${prefix}/terraform.tfstate"]
  lock_keys         = [for key in local.state_keys : "${key}.tflock"]
  bucket_arn        = "arn:${data.aws_partition.current.partition}:s3:::${var.state_bucket_name}"
  # Plan refreshes these services. No s3:GetObject on "*", and no iam write.
  plan_read_actions = [
    "ec2:Describe*",
    "elasticloadbalancing:Describe*",
    "ecs:Describe*",
    "ecs:List*",
    "ecr:Describe*",
    "ecr:GetLifecyclePolicy",
    "ecr:GetRepositoryPolicy",
    "ecr:ListTagsForResource",
    "rds:Describe*",
    "rds:ListTagsForResource",
    "logs:Describe*",
    "logs:ListTagsForResource",
    "cloudwatch:Describe*",
    "cloudwatch:Get*",
    "cloudwatch:List*",
    "sqs:GetQueueAttributes",
    "sqs:GetQueueUrl",
    "sqs:ListQueueTags",
    "sqs:ListQueues",
    "secretsmanager:DescribeSecret",
    "secretsmanager:GetResourcePolicy",
    "secretsmanager:ListSecrets",
    "secretsmanager:ListSecretVersionIds",
    "iam:GetRole",
    "iam:GetRolePolicy",
    "iam:ListRolePolicies",
    "iam:ListAttachedRolePolicies",
    "iam:ListRoleTags",
    "iam:GetOpenIDConnectProvider",
    "iam:ListOpenIDConnectProviders",
    "kms:DescribeKey",
    "kms:GetKeyPolicy",
    "kms:GetKeyRotationStatus",
    "kms:ListResourceTags",
    "kms:ListAliases",
    "sts:GetCallerIdentity",
    "tag:GetResources",
  ]
}

data "aws_iam_policy_document" "github_plan" {
  statement {
    actions = ["sts:AssumeRoleWithWebIdentity"]
    principals {
      type        = "Federated"
      identifiers = [local.oidc_provider_arn]
    }
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:aud"
      values   = ["sts.amazonaws.com"]
    }
    # Environment subject, and only the plan workflow as it exists on main.
    # workflow_dispatch from another ref uses that ref's workflow file; this
    # condition refuses it. A missing GitHub environment has no required
    # reviewers, and private repositories can require reviewers only on a
    # paid plan, so the workflow pin is the control that is always available.
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:sub"
      values   = ["repo:${var.github_repo}:environment:${var.plan_environment}"]
    }
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:job_workflow_ref"
      values   = ["${var.github_repo}/.github/workflows/${var.plan_workflow}@refs/heads/main"]
    }
  }
}

resource "aws_iam_role" "plan" {
  name               = "${var.role_name_prefix}-gha-plan"
  description        = "GitHub Actions plan for ${var.github_repo}. Reads this stack and writes only Terraform lock objects."
  assume_role_policy = data.aws_iam_policy_document.github_plan.json
}

data "aws_iam_policy_document" "plan" {
  statement {
    sid       = "PlanRead"
    actions   = local.plan_read_actions
    resources = ["*"]
  }

  # Bucket configuration for the export buckets this stack creates. Not GetObject:
  # that would read export payloads.
  statement {
    sid = "ExportBucketConfig"
    actions = [
      "s3:GetAccelerateConfiguration",
      "s3:GetBucketAcl",
      "s3:GetBucketCORS",
      "s3:GetBucketLocation",
      "s3:GetBucketLogging",
      "s3:GetBucketObjectLockConfiguration",
      "s3:GetBucketOwnershipControls",
      "s3:GetBucketPolicy",
      "s3:GetBucketPolicyStatus",
      "s3:GetBucketPublicAccessBlock",
      "s3:GetBucketRequestPayment",
      "s3:GetBucketTagging",
      "s3:GetBucketVersioning",
      "s3:GetBucketWebsite",
      "s3:GetEncryptionConfiguration",
      "s3:GetLifecycleConfiguration",
      "s3:GetReplicationConfiguration",
      "s3:ListBucket",
    ]
    resources = ["arn:${data.aws_partition.current.partition}:s3:::${var.role_name_prefix}-*"]
  }

  statement {
    sid       = "StateList"
    actions   = ["s3:ListBucket"]
    resources = [local.bucket_arn]
    condition {
      test     = "StringLike"
      variable = "s3:prefix"
      values   = concat(local.state_keys, local.lock_keys, [for prefix in var.state_key_prefixes : "${prefix}/*"])
    }
  }

  statement {
    sid     = "StateRead"
    actions = ["s3:GetObject", "s3:GetObjectVersion"]
    resources = [
      for key in concat(local.state_keys, local.lock_keys) : "${local.bucket_arn}/${key}"
    ]
  }

  # use_lockfile writes {key}.tflock and deletes it when the plan finishes.
  # The state object itself is not writable: this role cannot apply.
  statement {
    sid     = "StateLock"
    actions = ["s3:PutObject", "s3:DeleteObject"]
    resources = [
      for key in local.lock_keys : "${local.bucket_arn}/${key}"
    ]
  }
}

resource "aws_iam_role_policy" "plan" {
  name   = "plan"
  role   = aws_iam_role.plan.id
  policy = data.aws_iam_policy_document.plan.json
}
