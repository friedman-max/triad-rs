# Local MiniStack provider. Every endpoint points at the emulator, and the credentials are
# the dummy key "test", which real AWS rejects. Variable validation refuses any host other
# than localhost, 127.0.0.1, ministack, or host.docker.internal, so this root cannot be
# pointed at amazonaws.com.
terraform {
  required_version = ">= 1.6" # also works with OpenTofu >= 1.6

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }
}

provider "aws" {
  region                      = var.aws_region
  access_key                  = "test"
  secret_key                  = "test"
  s3_use_path_style           = true
  skip_credentials_validation = true
  skip_metadata_api_check     = true
  skip_requesting_account_id  = true

  # Ignore ambient credentials and config so a developer AWS profile cannot leak in.
  shared_credentials_files = []
  shared_config_files      = []

  default_tags {
    tags = {
      Project   = "triad-bank"
      ManagedBy = "terraform"
      Stack     = "local"
    }
  }

  endpoints {
    s3             = var.ministack_endpoint
    dynamodb       = var.ministack_endpoint
    sqs            = var.ministack_endpoint
    sns            = var.ministack_endpoint
    lambda         = var.ministack_endpoint
    iam            = var.ministack_endpoint
    ec2            = var.ministack_endpoint
    ecs            = var.ministack_endpoint
    cloudformation = var.ministack_endpoint
    route53        = var.ministack_endpoint
    cloudwatch     = var.ministack_endpoint
    secretsmanager = var.ministack_endpoint
    ssm            = var.ministack_endpoint
    kms            = var.ministack_endpoint
    rds            = var.ministack_endpoint
    sts            = var.ministack_endpoint
  }
}
