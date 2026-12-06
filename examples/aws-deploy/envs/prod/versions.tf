# Remote state in S3 with Terraform's native lockfile (Terraform >= 1.10).
# Values come from -backend-config or backend.hcl, which is git-ignored.
# `terraform init -backend=false` validates this directory with no AWS account.
terraform {
  required_version = ">= 1.10"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }

  backend "s3" {}
}

provider "aws" {
  region = var.aws_region

  default_tags {
    tags = {
      Project     = var.name
      ManagedBy   = "terraform"
      Environment = "prod"
    }
  }
}
